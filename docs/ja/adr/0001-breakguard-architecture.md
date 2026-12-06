> 言語: [English](../../adr/0001-breakguard-architecture.md) | **日本語**

# ADR-0001: BreakGuard アーキテクチャ（2 層サービス/UI 構成・OS 非依存コア・Windows 11 強制機構）

## 1. 背景と制約

Windows 11 以降の環境において、管理者が指定した非管理者アカウント（標準ユーザー / `Power Users`）に対し、軽量な単一 Rust バイナリで以下を確実に強制する仕組みが必要です。

1. **利用 / 休憩サイクル:** `20` 分利用 → 自動画面ロック → `10` 分間の強制休憩 → 経過後に再び `20` 分利用可能。
2. **休憩中の全画面警告:** 10 分の休憩中に再サインインすると、タスクバーを含め全画面を覆うオーバーレイ（`「今は休憩時間なので HH:mm までは使えません」`）を表示し、7 秒のカウントダウン後（または「今すぐロック」ボタン押下）に自動ロックする。この間、`Win`、`Alt+Tab`、`Shift+Tab`、`Win+Tab` 等による画面切り替えを阻止する。
3. **改ざん・停止耐性:** 非管理者アカウントからデーモン、バイナリ、設定、永続化されたタイマー状態を停止・削除・改変できないこと。
4. **OS 時刻準拠と将来の macOS 対応:** 表示時刻（`HH:mm`）は OS のローカルタイムゾーン（JST `+09:00` 等）に従う。将来の macOS バックエンド（`launchd` + `CGSession`）とコアロジックを共有できるよう、リポジトリ名・クレート名に OS 名を含めない。

---

## 2. 決定事項

### 2.1 クレート分割（`breakguard-core` ＋ プラットフォーム実装 ＋ 単一バイナリ）
- **`crates/breakguard-core`**: 明示的な Unix エポック秒（`now_epoch: i64`）を受け取る純粋な決定論的ステートマシン（`config.rs`, `state.rs`, `i18n.rs`, `platform.rs`）。Win32 API に一切依存せず、Windows / Linux / macOS の全環境でビルドおよび単体テストが可能。
- **`crates/breakguard-win`**: Windows 11 バックエンド（`#![cfg(windows)]`）。単一バイナリ `breakguard.exe` に統合し、サブコマンドでモード（`install`, `service`, `overlay`, `tray` 等）を切り替える。

### 2.2 Windows 11 における 2 層権限モデル
ユーザー権限のタスクスケジューラ起動のみでは、子どもアカウントからタスクマネージャーでプロセスを終了できてしまいます。そのため以下の 2 層に分離します。
- **第 1 層 — 特権サービス（`BreakGuard`、`LocalSystem` 権限）:**
  - `SERVICE_CONTROL_SESSIONCHANGE`（ログオン / ロック解除 / ロック / ログオフ）および電源イベントを受信する。
  - 1 秒間隔の制御ループで利用時間を監視し、予告通知の発行、`state.json` のアトミック保存、および `WTSQueryUserToken` + `DuplicateTokenEx` + `CreateProcessAsUserW`（`winsta0\default`）によるユーザーセッション内 UI プロセスの起動を行う。
  - オーバーレイ側でプロセス強制終了や `Ctrl+Alt+Del` が行われても、サービス側が独立して `overlay_seconds`（7 秒）後に `WTSDisconnectSession` で確実にセッションをロックする。
- **第 2 層 — セッション UI（`overlay` と `tray`）:**
  - `overlay`: `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` を設定した上で全モニターの `rcMonitor` 領域全体（タスクバー含む）を `WS_EX_TOPMOST | WS_EX_TOOLWINDOW` で覆い、`WH_KEYBOARD_LL` で切り替え系ショートカットを遮断する。
  - `tray`: `state.json` に記録された通知イベントを読み取り、`Shell_NotifyIconW`（`NIF_INFO`）でネイティブ通知を表示するとともに、トレイのツールチップで現在の利用可能時刻（`HH:mm`）を常時確認できるようにする。アクティブ中に終了された場合はサービスが自動で再起動する。

### 2.3 NTFS ACL 保護と再起動耐性
- `C:\Program Files\breakguard`: `SYSTEM` と `Administrators` にフルコントロール、`Users` には読み取り・実行のみ許可（削除・リネーム・上書き不可）。
- `C:\ProgramData\breakguard`: `SYSTEM` と `Administrators` にフルコントロール、`Users` には読み取りのみ許可（`tray` からの参照は可能だが改ざん・削除不可）。
- `C:\ProgramData\breakguard\logs`: `SYSTEM` と `Administrators` のみアクセス可。
- サービス起動時（`reconcile_on_startup`）に、休憩中（`Break`）の終了時刻 `break_until_epoch` が未来であればそのまま休憩を継続し、再起動による休憩リセットを防止する。オフライン / スリープ時間が `break_minutes` 未満なら残り時間を `Paused` として引き継ぎ、`break_minutes` 以上なら `Idle` へリセットする。

---

## 3. 脅威モデルとトレードオフ

- **`Ctrl+Alt+Del` をフックで遮断しない理由:** `Ctrl+Alt+Del`（SAS）は Windows のセキュリティ設計上 `WH_KEYBOARD_LL` で捕捉できません。危険な Credential Provider 改造ではなく、`LocalSystem` サービス側で 7 秒カウントと `WTSDisconnectSession` を独立実行することで、時間稼ぎを無効化しています。
- **WinRT Toast ではなく `Shell_NotifyIconW` を採用した理由:** スタートメニューへのショートカット登録（AUMID）を必要とせず、サービスから `CreateProcessAsUserW` で起動した任意のユーザーセッション内プロセスで安定してネイティブ通知を出せるためです。
