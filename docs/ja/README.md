> 言語: [English](../../README.md) | **日本語**

# breakguard

**Rust** で実装されたクロスプラットフォーム対応のペアレンタル・スクリーンタイム強制休憩ツールです。指定した非管理者アカウントに対し、**「20 分利用 → 10 分休憩（強制ロック）」**のサイクルを自動で適用します。まず **Windows 11 以降** に対応し、将来の **macOS** 対応を見据えて OS 非依存のコアロジックを分離しています。

---

## 主な機能

- **自動 利用 / 休憩サイクル（既定：20 分利用 / 10 分休憩）:**
  - 対象ユーザーがサインインまたはロック解除すると、利用タイマー（既定 `20` 分）が開始され、OS のローカル時刻（JST `+09:00` 等）で **「`HH:mm` まで使えます」** と通知します。
  - ロック直前の予告通知（既定：残り `3` 分・`1` 分）も自動で表示されます。
  - 利用時間が終了すると画面が自動でロックされ、`10` 分間の休憩時間に入ります。
- **回避困難な全画面休憩オーバーレイ（7 秒自動ロック ＋「今すぐロック」）:**
  - 休憩時間中に再度サインインすると、マルチモニター・高 DPI（125%/150% 等）対応の全画面ウィンドウがタスクバーごと画面を覆い、**「今は休憩時間なので `HH:mm` までは使えません」** と表示します。
  - `7` 秒カウントダウン後に自動で画面ロックがかかります（**「今すぐロック」** ボタンも搭載）。
  - 低レベルキーボードフック（`WH_KEYBOARD_LL`）により `Win`、`Alt+Tab`、`Shift+Tab`、`Win+Tab`、`Alt+Esc`、`Ctrl+Esc`、`Ctrl+Shift+Esc`、`Alt+F4` を無効化します。また、`Ctrl+Alt+Del` やプロセス強制終了を試みても、`LocalSystem` サービス側が独立して 7 秒後に必ずセッションをロックします。
- **非管理者アカウントからの削除・停止を防止:**
  - バックグラウンド本体は `LocalSystem` 権限の Windows サービス（`BreakGuard`）として動作し、クラッシュ時も自動復旧します。
  - 実行バイナリ（`C:\Program Files\breakguard\`）と設定・状態ファイル（`C:\ProgramData\breakguard\`）に NTFS ACL を設定し、`SYSTEM` と `Administrators` 以外の書き込み・削除・リネームを拒否します。
- **離席・スリープ・再起動をまたぐ永続化:**
  - 手動ロックやスリープの時間が **休憩時間未満（10 分未満）** の場合は残り利用時間を保持したまま一時停止・再開します。
  - **10 分以上** 離席・ロックした場合は休憩完了とみなし、次のサインイン時に新しい `20` 分枠へリセットします。
  - 状態は `state.json` にアトミック保存されるため、休憩中に PC を再起動しても終了時刻まで休憩ロックが維持されます。
- **ネイティブ通知 ＆ タスクトレイ常駐:**
  - サインイン時の利用終了時刻通知や予告通知に加え、タスクトレイのアイコンからいつでも「`HH:mm` まで利用可能（残り X 分）」を確認できます。
  - 表示言語は OS の UI 言語（日本語 / 英語）を自動判別します（設定ファイルで固定も可能）。
  - 休憩オーバーレイとネイティブ通知は、Windows のシステム設定（ライト / ダークモード）に自動で追従します。

---

## クイックスタート（Windows 11 以降）

### 1. ダウンロード / インストール

#### 方法 A: PowerShell ワンライナーインストーラー（推奨）

最新の GitHub Release から SHA-256 検証付きで `breakguard.exe` を取得し、`PATH` に追加します：

```powershell
irm https://github.com/theta-mynd/breakguard/releases/latest/download/install.ps1 | iex
```

**管理者として実行** した PowerShell で対象ユーザーを指定して一括セットアップする場合：

```powershell
$env:BREAKGUARD_USER = "<子どもアカウント名>"
irm https://github.com/theta-mynd/breakguard/releases/latest/download/install.ps1 | iex
```

#### 方法 B: GitHub Releases から Zip を手動ダウンロード

1. [GitHub Releases](https://github.com/theta-mynd/breakguard/releases/latest) から `breakguard-v0.1.1-x86_64-pc-windows-msvc.zip`（および必要に応じて `.sha256`）をダウンロードします。
2. 任意のフォルダー（例: `C:\Tools\breakguard\`）へ `breakguard.exe` を展開します。

### 2. 休憩オーバーレイのプレビュー確認（管理者権限不要・ロックなし）

```powershell
breakguard overlay --until-epoch ([DateTimeOffset]::UtcNow.AddMinutes(10).ToUnixTimeSeconds()) --seconds 7 --preview
```

`--preview` モードでは `Esc` キーでいつでも安全に閉じることができます。

### 3. 管理者として対象アカウントへ設置（管理者 PowerShell）

方法 A（`BREAKGUARD_USER` なし）または方法 B でバイナリのみ配置した場合は、**管理者として実行** した PowerShell で以下を実行します：

```powershell
breakguard install --user "<子どもアカウント名>"
```

実行内容：
1. `<子どもアカウント名>` の Windows SID を解決し、ローカル `Administrators` に属していないことを確認します（テスト等で管理者アカウントを指定する場合のみ `--force-admin` が必要）。
2. `breakguard.exe` を `C:\Program Files\breakguard\breakguard.exe` へ配置します。
3. `C:\ProgramData\breakguard\config.toml` を作成し、非管理者からの改ざんを防ぐ NTFS ACL を適用します。
4. `LocalSystem` 権限の Windows サービス `BreakGuard` を登録・起動します。

---

## CLI コマンド一覧

| コマンド | 管理者権限 | 説明 |
| :--- | :---: | :--- |
| `breakguard install --user <USER>` | 必要 | バイナリ・ACL・設定・`BreakGuard` サービスを設置し対象ユーザーを登録 |
| `breakguard add-user --user <USER>` | 必要 | 対象ユーザーを追加（稼働中のサービスが自動リロード） |
| `breakguard remove-user --user <USER>` | 必要 | 対象ユーザーを管理対象から削除 |
| `breakguard status [--user <USER>]` | 不要 | サービス稼働状態と各ユーザーのフェーズ・終了時刻（`HH:mm`）を表示 |
| `breakguard reset --user <USER>` / `--all` | 必要 | 対象ユーザーのタイマー状態を `Idle` にリセット |
| `breakguard uninstall [--purge]` | 必要 | サービス停止・削除およびバイナリ削除（`--purge` で `C:\ProgramData\breakguard` も削除） |
| `breakguard overlay --until-epoch <N> [--preview]` | 不要 | 休憩オーバーレイ画面を起動 |

### 設置オプション

```text
--active-minutes <N>    1 サイクルの利用時間（分、既定: 20）
--break-minutes <N>     休憩時間（分、既定: 10）
--overlay-seconds <N>   休憩画面から自動ロックまでの秒数（既定: 7）
--warn-minutes <LIST>   ロック前の予告通知タイミング（既定: 3,1）
--lang <auto|en|ja>     表示言語（既定: auto）
--force-admin           ローカル Administrators 所属アカウントへの設置を許可
```

---

## 設定ファイル（`C:\ProgramData\breakguard\config.toml`）

```toml
active_minutes = 20
break_minutes = 10
overlay_seconds = 7
warn_minutes = [3, 1]
language = "auto"

[[managed_users]]
sid = "S-1-5-21-..."
username = "child"
```

稼働中の `BreakGuard` サービスは `config.toml` の更新時刻を監視しており、変更は 1 秒以内に自動反映されます。

---

## アーキテクチャ

```text
crates/
├── breakguard-core/   # OS 非依存のステートマシン・TOML 設定・ローカル時刻 HH:mm・日英 i18n
├── breakguard-win/    # Windows 11 バックエンド（LocalSystem サービス・WTS・NTFS ACL・オーバーレイ・トレイ）
└── breakguard/        # 単一 CLI バイナリ
```

詳細な設計判断・脅威モデル・将来の macOS 対応境界については [ADR-0001: BreakGuard アーキテクチャ](../adr/0001-breakguard-architecture.md) を参照してください。

---

## 開発・ビルド・テスト

Rust（`1.85+`、`1.100.0` で検証済み）が必要です：

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --locked
```

単一バイナリは `target\release\breakguard.exe` に生成されます。

---

## ライセンス

MIT License — `Copyright (c) 2026 theta-mynd`。詳細は [LICENSE](../../LICENSE) を参照してください。
