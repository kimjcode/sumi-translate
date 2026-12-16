import type { PermissionStatus } from "../services/api";

// 「重新啟動 Sumi」按鈕只在 pending（已授權、但還收不到按鍵）時出現：
// macOS 授權輸入監控後要重開 Sumi 才生效；denied 重開沒用，ready 不需要。
export function showRestartButton(status: PermissionStatus | null): boolean {
  return status === "pending";
}
