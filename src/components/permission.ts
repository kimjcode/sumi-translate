import type { PermissionStatus } from "../services/api";

// 「重新啟動 Sumi」按鈕何時出現：macOS 授權輸入監控後要重開 Sumi 才生效。
// - needs_restart（執行中才授權、還收不到按鍵）：一律顯示。
// - denied：同一程序內授權狀態可能一直不更新（實機 macOS 27.3：系統問「結束並重新打開」時按了「稍後」），
//   所以使用者按過「啟用權限」或展開疑難排解後也顯示；還沒動作前不顯示（重開沒用）。
// - waiting_first_key（啟動時就有權限，已重開過）、ready：不需要。
export function showRestartButton(
  status: PermissionStatus | null,
  onboarding: { requested: boolean; troubleOpen: boolean } = { requested: false, troubleOpen: false },
): boolean {
  if (status === "needs_restart") return true;
  if (status === "denied") return onboarding.requested || onboarding.troubleOpen;
  return false;
}

// 設定頁持續輪詢權限狀態，直到 ready（監聽確實收到按鍵）為止。
export function shouldKeepPolling(status: PermissionStatus | null): boolean {
  return status !== "ready";
}
