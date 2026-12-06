use crate::paths::{
    CONFIG_PATH, INSTALL_EXE, Result, SERVICE_NAME, STATE_PATH, append_log, load_config,
    load_state, save_state,
};
use crate::session::{
    ChildProcessHandle, enumerate_active_user_sessions, lock_session, query_session_sid,
    spawn_in_user_session,
};
use breakguard_core::{Config, Phase, SessionInfo, StateAction, StateStore};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, SystemTime};
use windows_service::service::{
    PowerEventParam, ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState,
    ServiceStatus, ServiceType, SessionChangeReason,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};

enum ServiceEvent {
    Stop,
    SessionLogon(u32),
    SessionLogoff(u32),
    SessionLock(u32),
    SessionUnlock(u32),
    PowerSuspend,
    PowerResume,
}

struct ActiveOverlay {
    sid: String,
    handle: ChildProcessHandle,
    deadline_epoch: i64,
}

struct ActiveTray {
    sid: String,
    handle: ChildProcessHandle,
}

define_windows_service!(ffi_service_main, service_main);

/// Entrypoint invoked when the executable is started by Windows SCM.
pub fn run_service() -> Result<()> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main)?;
    Ok(())
}

fn service_main(_arguments: Vec<OsString>) {
    if let Err(err) = run_service_loop() {
        append_log(&format!("service exited with error: {err}"));
    }
}

fn make_status(state: ServiceState, controls: ServiceControlAccept) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: controls,
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    }
}

fn config_mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

fn current_exe_for_spawn() -> std::path::PathBuf {
    let install_path = Path::new(INSTALL_EXE);
    if install_path.exists() {
        install_path.to_path_buf()
    } else {
        std::env::current_exe().unwrap_or_else(|_| install_path.to_path_buf())
    }
}

fn process_actions(
    actions: Vec<StateAction>,
    config: &Config,
    sessions: &[SessionInfo],
    overlays: &mut HashMap<u32, ActiveOverlay>,
    trays: &mut HashMap<u32, ActiveTray>,
    now: i64,
) {
    let exe = current_exe_for_spawn();
    for action in actions {
        match action {
            StateAction::NotifySessionStart {
                sid,
                lock_at_epoch,
                remaining_minutes,
            } => {
                append_log(&format!(
                    "session active sid={sid} lock_at={lock_at_epoch} rem_min={remaining_minutes}"
                ));
            }
            StateAction::NotifyPreLockWarning {
                sid,
                remaining_minutes,
                ..
            } => {
                append_log(&format!(
                    "pre-lock warning sid={sid} rem_min={remaining_minutes}"
                ));
            }
            StateAction::LockSessionNow { sid } => {
                for sess in sessions
                    .iter()
                    .filter(|s| s.unlocked && s.sid.eq_ignore_ascii_case(&sid))
                {
                    if let Some(tray) = trays.remove(&sess.session_id) {
                        tray.handle.terminate();
                    }
                    if let Err(err) = lock_session(sess.session_id) {
                        append_log(&format!(
                            "failed to lock session {}: {err}",
                            sess.session_id
                        ));
                    } else {
                        append_log(&format!("locked session {} (sid={sid})", sess.session_id));
                    }
                }
            }
            StateAction::ShowBreakOverlay {
                sid,
                break_until_epoch,
                overlay_seconds,
            } => {
                for sess in sessions
                    .iter()
                    .filter(|s| s.unlocked && s.sid.eq_ignore_ascii_case(&sid))
                {
                    if overlays.contains_key(&sess.session_id) {
                        continue;
                    }
                    if let Some(tray) = trays.remove(&sess.session_id) {
                        tray.handle.terminate();
                    }
                    let args = vec![
                        "overlay".to_string(),
                        "--until-epoch".to_string(),
                        break_until_epoch.to_string(),
                        "--seconds".to_string(),
                        overlay_seconds.to_string(),
                        "--lang".to_string(),
                        config.language.to_string(),
                    ];
                    match spawn_in_user_session(sess.session_id, &exe, &args) {
                        Ok(handle) => {
                            append_log(&format!(
                                "spawned break overlay session={} sid={sid} until={break_until_epoch}",
                                sess.session_id
                            ));
                            overlays.insert(
                                sess.session_id,
                                ActiveOverlay {
                                    sid: sid.clone(),
                                    handle,
                                    deadline_epoch: now + i64::from(overlay_seconds),
                                },
                            );
                        }
                        Err(err) => {
                            append_log(&format!(
                                "overlay spawn failed for session {} ({err}); locking immediately",
                                sess.session_id
                            ));
                            let _ = lock_session(sess.session_id);
                        }
                    }
                }
            }
        }
    }
}

fn ensure_trays(
    config: &Config,
    store: &StateStore,
    sessions: &[SessionInfo],
    overlays: &HashMap<u32, ActiveOverlay>,
    trays: &mut HashMap<u32, ActiveTray>,
) {
    let exe = current_exe_for_spawn();

    // Clean up stale or exited tray handles.
    let stale_ids: Vec<u32> = trays
        .iter()
        .filter(|(sess_id, tray)| {
            !tray.handle.is_running()
                || overlays.contains_key(sess_id)
                || !sessions
                    .iter()
                    .any(|s| s.session_id == **sess_id && s.unlocked)
                || !config.is_managed_sid(&tray.sid)
        })
        .map(|(id, _)| *id)
        .collect();
    for id in stale_ids {
        if let Some(tray) = trays.remove(&id) {
            tray.handle.terminate();
        }
    }

    // Ensure unlocked managed sessions not currently in Break have an active tray icon.
    for sess in sessions {
        if !sess.unlocked || !config.is_managed_sid(&sess.sid) {
            continue;
        }
        if overlays.contains_key(&sess.session_id) || trays.contains_key(&sess.session_id) {
            continue;
        }
        let in_break = store
            .users
            .get(&sess.sid)
            .is_some_and(|u| matches!(u.phase, Phase::Break { .. }));
        if in_break {
            continue;
        }

        let args = vec!["tray".to_string(), "--sid".to_string(), sess.sid.clone()];
        if let Ok(handle) = spawn_in_user_session(sess.session_id, &exe, &args) {
            trays.insert(
                sess.session_id,
                ActiveTray {
                    sid: sess.sid.clone(),
                    handle,
                },
            );
        }
    }
}

fn run_service_loop() -> Result<()> {
    let (tx, rx) = mpsc::channel::<ServiceEvent>();

    let event_handler = move |control_event| -> ServiceControlHandlerResult {
        match control_event {
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            ServiceControl::Stop | ServiceControl::Shutdown => {
                let _ = tx.send(ServiceEvent::Stop);
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::SessionChange(param) => {
                let sid = param.notification.session_id;
                match param.reason {
                    SessionChangeReason::SessionLogon => {
                        let _ = tx.send(ServiceEvent::SessionLogon(sid));
                    }
                    SessionChangeReason::SessionUnlock => {
                        let _ = tx.send(ServiceEvent::SessionUnlock(sid));
                    }
                    SessionChangeReason::SessionLock => {
                        let _ = tx.send(ServiceEvent::SessionLock(sid));
                    }
                    SessionChangeReason::SessionLogoff => {
                        let _ = tx.send(ServiceEvent::SessionLogoff(sid));
                    }
                    _ => {}
                }
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::PowerEvent(param) => {
                match param {
                    PowerEventParam::Suspend => {
                        let _ = tx.send(ServiceEvent::PowerSuspend);
                    }
                    PowerEventParam::ResumeAutomatic | PowerEventParam::ResumeSuspend => {
                        let _ = tx.send(ServiceEvent::PowerResume);
                    }
                    _ => {}
                }
                ServiceControlHandlerResult::NoError
            }
            _ => ServiceControlHandlerResult::NotImplemented,
        }
    };

    let status_handle = service_control_handler::register(SERVICE_NAME, event_handler)?;
    let accepted = ServiceControlAccept::STOP
        | ServiceControlAccept::SHUTDOWN
        | ServiceControlAccept::SESSION_CHANGE
        | ServiceControlAccept::POWER_EVENT;
    status_handle.set_service_status(make_status(ServiceState::Running, accepted))?;
    append_log("BreakGuard service started");

    let config_path = Path::new(CONFIG_PATH);
    let state_path = Path::new(STATE_PATH);

    let mut config = load_config(config_path).unwrap_or_default();
    let mut last_cfg_mtime = config_mtime(config_path);
    let mut store = load_state(state_path).unwrap_or_default();
    let mut overlays: HashMap<u32, ActiveOverlay> = HashMap::new();
    let mut trays: HashMap<u32, ActiveTray> = HashMap::new();

    let now = chrono::Utc::now().timestamp();
    let initial_sessions = enumerate_active_user_sessions();
    let unlocked_sids: Vec<String> = initial_sessions
        .iter()
        .filter(|s| s.unlocked)
        .map(|s| s.sid.clone())
        .collect();
    let startup_actions = store.reconcile_on_startup(&config, now, &unlocked_sids);
    let _ = save_state(state_path, &store);
    process_actions(
        startup_actions,
        &config,
        &initial_sessions,
        &mut overlays,
        &mut trays,
        now,
    );
    ensure_trays(&config, &store, &initial_sessions, &overlays, &mut trays);

    let mut last_persist_epoch = now;
    let mut prev_store = store.clone();

    loop {
        let mut stop_requested = false;
        let mut pending_events = Vec::new();
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(ev) => {
                pending_events.push(ev);
                while let Ok(more) = rx.try_recv() {
                    pending_events.push(more);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => stop_requested = true,
        }

        let now = chrono::Utc::now().timestamp();
        let current_mtime = config_mtime(config_path);
        if current_mtime != last_cfg_mtime {
            if let Ok(new_cfg) = load_config(config_path) {
                config = new_cfg;
                append_log("reloaded config.toml");
            }
            last_cfg_mtime = current_mtime;
        }

        let sessions = enumerate_active_user_sessions();

        for ev in pending_events {
            match ev {
                ServiceEvent::Stop => stop_requested = true,
                ServiceEvent::SessionLogon(sess_id) | ServiceEvent::SessionUnlock(sess_id) => {
                    if let Some(sid) = sessions
                        .iter()
                        .find(|s| s.session_id == sess_id)
                        .map(|s| s.sid.clone())
                        .or_else(|| query_session_sid(sess_id).ok())
                    {
                        let actions = store.on_sign_in_or_unlock(&config, &sid, now);
                        process_actions(
                            actions,
                            &config,
                            &sessions,
                            &mut overlays,
                            &mut trays,
                            now,
                        );
                    }
                }
                ServiceEvent::SessionLock(sess_id) | ServiceEvent::SessionLogoff(sess_id) => {
                    if let Some(overlay) = overlays.remove(&sess_id) {
                        overlay.handle.terminate();
                    }
                    if let Some(tray) = trays.remove(&sess_id) {
                        tray.handle.terminate();
                    }
                    if let Some(sid) = sessions
                        .iter()
                        .find(|s| s.session_id == sess_id)
                        .map(|s| s.sid.clone())
                        .or_else(|| query_session_sid(sess_id).ok())
                    {
                        store.on_lock_or_sign_out(&config, &sid, now);
                    }
                }
                ServiceEvent::PowerSuspend => {
                    for sess in sessions.iter().filter(|s| s.unlocked) {
                        store.on_lock_or_sign_out(&config, &sess.sid, now);
                    }
                }
                ServiceEvent::PowerResume => {
                    let unlocked: Vec<String> = sessions
                        .iter()
                        .filter(|s| s.unlocked)
                        .map(|s| s.sid.clone())
                        .collect();
                    let actions = store.reconcile_on_startup(&config, now, &unlocked);
                    process_actions(actions, &config, &sessions, &mut overlays, &mut trays, now);
                }
            }
        }

        if stop_requested {
            break;
        }

        // Enforce active overlay deadlines & early termination.
        let finished_overlays: Vec<u32> = overlays
            .iter()
            .filter(|(_, ov)| !ov.handle.is_running() || now >= ov.deadline_epoch)
            .map(|(sess_id, _)| *sess_id)
            .collect();
        for sess_id in finished_overlays {
            if let Some(ov) = overlays.remove(&sess_id) {
                ov.handle.terminate();
                if let Err(err) = lock_session(sess_id) {
                    append_log(&format!(
                        "overlay deadline lock failed session={sess_id}: {err}"
                    ));
                } else {
                    append_log(&format!(
                        "overlay enforced lock session={sess_id} sid={}",
                        ov.sid
                    ));
                }
            }
        }

        let unlocked_sids: Vec<String> = sessions
            .iter()
            .filter(|s| s.unlocked)
            .map(|s| s.sid.clone())
            .collect();
        let overlay_sids: Vec<String> = overlays.values().map(|o| o.sid.clone()).collect();

        let tick_actions = store.on_tick(&config, now, &unlocked_sids, &overlay_sids);
        process_actions(
            tick_actions,
            &config,
            &sessions,
            &mut overlays,
            &mut trays,
            now,
        );
        ensure_trays(&config, &store, &sessions, &overlays, &mut trays);

        let any_active = store
            .users
            .values()
            .any(|u| matches!(u.phase, Phase::Active { .. }));
        if store != prev_store || (any_active && now - last_persist_epoch >= 15) {
            if let Err(err) = save_state(state_path, &store) {
                append_log(&format!("failed to save state.json: {err}"));
            } else {
                prev_store = store.clone();
                last_persist_epoch = now;
            }
        }
    }

    for (_, ov) in overlays.drain() {
        ov.handle.terminate();
    }
    for (_, tray) in trays.drain() {
        tray.handle.terminate();
    }
    let _ = save_state(state_path, &store);
    append_log("BreakGuard service stopped");
    status_handle.set_service_status(make_status(
        ServiceState::Stopped,
        ServiceControlAccept::empty(),
    ))?;
    Ok(())
}
