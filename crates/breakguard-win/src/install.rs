use crate::acl::{harden_data_dir, harden_install_dir, harden_logs_dir};
use crate::paths::{
    CONFIG_PATH, DATA_DIR, INSTALL_DIR, INSTALL_EXE, LOG_DIR, Result, SERVICE_DESCRIPTION,
    SERVICE_DISPLAY_NAME, SERVICE_NAME, STATE_PATH, WinError, load_config, load_state, save_config,
    save_state,
};
use crate::users::{is_process_elevated, is_user_in_administrators, resolve_user_sid};
use breakguard_core::{Config, Language, Phase, format_local_hhmm, local_offset_string};
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::time::Duration;
use windows_service::service::{
    ServiceAccess, ServiceAction, ServiceActionType, ServiceErrorControl, ServiceFailureActions,
    ServiceFailureResetPeriod, ServiceInfo as WinServiceInfo, ServiceStartType, ServiceState,
    ServiceType,
};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

pub struct InstallOptions {
    pub user: String,
    pub active_minutes: u32,
    pub break_minutes: u32,
    pub overlay_seconds: u32,
    pub warn_minutes: Vec<u32>,
    pub language: Language,
    pub force_admin: bool,
}

fn require_elevation(action: &str) -> Result<()> {
    if !is_process_elevated()? {
        return Err(WinError::Message(format!(
            "Administrator privileges are required to {action}. Please run PowerShell as Administrator."
        )));
    }
    Ok(())
}

fn verify_target_user(username: &str, force_admin: bool) -> Result<breakguard_core::ManagedUser> {
    let managed = resolve_user_sid(username)?;
    if is_user_in_administrators(&managed.username)? {
        if !force_admin {
            return Err(WinError::Message(format!(
                "Warning: account '{}' ({}) belongs to the local Administrators group and can bypass non-admin protections. Pass --force-admin if you intentionally want to manage this account.",
                managed.username, managed.sid
            )));
        }
        eprintln!(
            "Warning: '{}' is in local Administrators; proceeding due to --force-admin.",
            managed.username
        );
    }
    Ok(managed)
}

fn stop_service_if_running(manager: &ServiceManager) -> Result<()> {
    let Ok(service) = manager.open_service(
        SERVICE_NAME,
        ServiceAccess::QUERY_STATUS | ServiceAccess::STOP,
    ) else {
        return Ok(());
    };
    let status = service.query_status()?;
    if status.current_state != ServiceState::Stopped {
        let _ = service.stop();
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(500));
            if let Ok(s) = service.query_status()
                && s.current_state == ServiceState::Stopped
            {
                break;
            }
        }
    }
    Ok(())
}

fn configure_service_recovery(service: &windows_service::service::Service) {
    let actions = vec![
        ServiceAction {
            action_type: ServiceActionType::Restart,
            delay: Duration::from_secs(5),
        },
        ServiceAction {
            action_type: ServiceActionType::Restart,
            delay: Duration::from_secs(5),
        },
        ServiceAction {
            action_type: ServiceActionType::Restart,
            delay: Duration::from_secs(10),
        },
    ];
    let failure_actions = ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86_400)),
        reboot_msg: None,
        command: None,
        actions: Some(actions),
    };
    let _ = service.update_failure_actions(failure_actions);
}

/// Installs the binary, ACLs, config, and `BreakGuard` Windows Service under `LocalSystem`.
pub fn install(opts: InstallOptions) -> Result<()> {
    require_elevation("install BreakGuard")?;
    let managed = verify_target_user(&opts.user, opts.force_admin)?;

    let install_dir = Path::new(INSTALL_DIR);
    let install_exe = Path::new(INSTALL_EXE);
    let data_dir = Path::new(DATA_DIR);
    let log_dir = Path::new(LOG_DIR);
    let config_path = Path::new(CONFIG_PATH);

    fs::create_dir_all(install_dir)?;
    fs::create_dir_all(data_dir)?;
    fs::create_dir_all(log_dir)?;

    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )?;
    stop_service_if_running(&manager)?;

    let current_exe = std::env::current_exe()?;
    if current_exe != install_exe {
        fs::copy(&current_exe, install_exe)?;
    }

    let mut cfg = if config_path.exists() {
        load_config(config_path)?
    } else {
        Config::default()
    };
    cfg.active_minutes = opts.active_minutes;
    cfg.break_minutes = opts.break_minutes;
    cfg.overlay_seconds = opts.overlay_seconds;
    cfg.warn_minutes = opts.warn_minutes;
    cfg.language = opts.language;
    cfg.upsert_user(managed.clone());
    save_config(config_path, &cfg)?;

    let state_path = Path::new(STATE_PATH);
    if !state_path.exists() {
        save_state(state_path, &breakguard_core::StateStore::default())?;
    }

    harden_install_dir(install_dir)?;
    harden_data_dir(data_dir)?;
    harden_logs_dir(log_dir)?;

    let service_info = WinServiceInfo {
        name: OsString::from(SERVICE_NAME),
        display_name: OsString::from(SERVICE_DISPLAY_NAME),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: install_exe.to_path_buf(),
        launch_arguments: vec![OsString::from("service")],
        dependencies: vec![],
        account_name: None, // LocalSystem
        account_password: None,
    };

    let service = match manager.open_service(
        SERVICE_NAME,
        ServiceAccess::CHANGE_CONFIG | ServiceAccess::START | ServiceAccess::QUERY_STATUS,
    ) {
        Ok(svc) => {
            svc.change_config(&service_info)?;
            svc
        }
        Err(_) => manager.create_service(
            &service_info,
            ServiceAccess::CHANGE_CONFIG | ServiceAccess::START | ServiceAccess::QUERY_STATUS,
        )?,
    };

    let _ = service.set_description(SERVICE_DESCRIPTION);
    configure_service_recovery(&service);
    service.start(&[] as &[&str])?;

    println!("Installed and started BreakGuard service.");
    println!("  Binary : {INSTALL_EXE}");
    println!("  Config : {CONFIG_PATH}");
    println!("  User   : {} ({})", managed.username, managed.sid);
    println!(
        "  Cycle  : {} min active / {} min break / {} s overlay",
        cfg.active_minutes, cfg.break_minutes, cfg.overlay_seconds
    );
    Ok(())
}

/// Stops and removes the `BreakGuard` service and installed binary.
pub fn uninstall(purge: bool) -> Result<()> {
    require_elevation("uninstall BreakGuard")?;
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    stop_service_if_running(&manager)?;

    if let Ok(service) = manager.open_service(SERVICE_NAME, ServiceAccess::DELETE) {
        service.delete()?;
        println!("Deleted service '{SERVICE_NAME}'.");
    } else {
        println!("Service '{SERVICE_NAME}' was not registered.");
    }

    let install_exe = Path::new(INSTALL_EXE);
    if install_exe.exists() {
        fs::remove_file(install_exe)?;
    }
    let install_dir = Path::new(INSTALL_DIR);
    if install_dir.exists() {
        let _ = fs::remove_dir(install_dir);
    }

    if purge {
        let data_dir = Path::new(DATA_DIR);
        if data_dir.exists() {
            fs::remove_dir_all(data_dir)?;
            println!("Purged {DATA_DIR}.");
        }
    }
    Ok(())
}

/// Adds a managed non-admin user to `config.toml`.
pub fn add_user(username: &str, force_admin: bool) -> Result<()> {
    require_elevation("add a managed user")?;
    let managed = verify_target_user(username, force_admin)?;
    let config_path = Path::new(CONFIG_PATH);
    let mut cfg = load_config(config_path)?;
    let inserted = cfg.upsert_user(managed.clone());
    save_config(config_path, &cfg)?;
    if inserted {
        println!("Added managed user: {} ({})", managed.username, managed.sid);
    } else {
        println!(
            "Updated managed user: {} ({})",
            managed.username, managed.sid
        );
    }
    Ok(())
}

/// Removes a managed user from `config.toml`.
pub fn remove_user(target: &str) -> Result<()> {
    require_elevation("remove a managed user")?;
    let config_path = Path::new(CONFIG_PATH);
    let mut cfg = load_config(config_path)?;
    let removed = cfg.remove_user(target).ok_or_else(|| {
        WinError::Message(format!(
            "user '{target}' is not registered in {CONFIG_PATH}"
        ))
    })?;
    save_config(config_path, &cfg)?;
    println!(
        "Removed managed user: {} ({})",
        removed.username, removed.sid
    );
    Ok(())
}

/// Resets timer state back to `Idle` for one user or all users.
pub fn reset(user: Option<&str>, all: bool) -> Result<()> {
    require_elevation("reset user state")?;
    if user.is_none() && !all {
        return Err(WinError::Message(
            "specify either --user <USERNAME> or --all".to_string(),
        ));
    }
    let state_path = Path::new(STATE_PATH);
    let mut store = load_state(state_path)?;
    let now = chrono::Utc::now().timestamp();
    let count = store.reset_user(if all { None } else { user }, now);
    save_state(state_path, &store)?;
    println!("Reset {count} user state record(s) to Idle.");
    Ok(())
}

/// Prints current service status, configuration, and per-user timer phases in OS local time.
pub fn status(filter_user: Option<&str>) -> Result<()> {
    let service_state =
        match ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
            .and_then(|m| m.open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS))
            .and_then(|s| s.query_status())
        {
            Ok(s) => format!("{:?}", s.current_state),
            Err(_) => "NotInstalled".to_string(),
        };

    let cfg = load_config(Path::new(CONFIG_PATH)).unwrap_or_default();
    let store = load_state(Path::new(STATE_PATH)).unwrap_or_default();
    let now = chrono::Utc::now().timestamp();
    let tz = local_offset_string();

    println!("Service : {SERVICE_NAME} ({service_state})");
    println!(
        "Policy  : {} min active / {} min break / {} s overlay / warn={:?} / lang={}",
        cfg.active_minutes, cfg.break_minutes, cfg.overlay_seconds, cfg.warn_minutes, cfg.language
    );
    println!("Timezone: OS local ({tz})");

    if cfg.managed_users.is_empty() {
        println!("Users   : (none configured)");
        return Ok(());
    }

    println!("Users:");
    for mu in &cfg.managed_users {
        if let Some(filter) = filter_user
            && !mu.username.eq_ignore_ascii_case(filter)
            && !mu.sid.eq_ignore_ascii_case(filter)
        {
            continue;
        }
        let phase_desc = match store.users.get(&mu.sid).map(|u| &u.phase) {
            None | Some(Phase::Idle) => "Idle".to_string(),
            Some(Phase::Active { lock_at_epoch, .. }) => {
                let hhmm = format_local_hhmm(*lock_at_epoch, false);
                let rem_min = (((*lock_at_epoch - now).max(0) + 59) / 60) as u32;
                format!("Active (until {hhmm}, ~{rem_min} min remaining)")
            }
            Some(Phase::Paused { remaining_secs, .. }) => {
                let rem_min = (((*remaining_secs).max(0) + 59) / 60) as u32;
                format!("Paused (~{rem_min} min remaining)")
            }
            Some(Phase::Break { break_until_epoch }) => {
                let hhmm = format_local_hhmm(*break_until_epoch, true);
                format!("Break (until {hhmm})")
            }
        };
        println!("  - {} ({}) : {}", mu.username, mu.sid, phase_desc);
    }
    Ok(())
}
