// 原文超過 2,000 字（後端 filter::MAX_TRANSLATE_CHARS）只翻前段時的提示，Glance 與 Workbench 共用（實機驗收 7.2）。
// 放在譯文下方獨立一行：Glance 原文區只顯示 3 行，接在原文後面會被裁掉。
export const TRUNCATED_NOTE = "原文超過 2,000 字，只翻譯了前 2,000 字";

export function truncationNote(truncated: boolean): string | null {
  return truncated ? TRUNCATED_NOTE : null;
}
