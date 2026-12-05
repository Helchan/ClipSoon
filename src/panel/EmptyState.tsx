/** Three empty-state branches from ui-spec §4.7 / §12.1. */

import { FILTER_LABELS, type HistoryFilter } from "../types";

interface EmptyStateProps {
  query: string;
  filter: HistoryFilter;
  hasHistory: boolean;
  onClearSearch: () => void;
}

export function EmptyState({
  query,
  filter,
  hasHistory,
  onClearSearch,
}: EmptyStateProps) {
  const searching = query.trim().length > 0;
  let title: string;
  let message: string;

  if (searching) {
    title = "没有找到匹配内容";
    message = "尝试更换关键词，或清除搜索后查看全部历史。";
  } else if (!hasHistory) {
    title = "还没有剪贴板历史";
    message = "复制文本、图片或文件后，内容会出现在这里。";
  } else {
    const label = filter === "all" ? "内容" : FILTER_LABELS[filter];
    title = `暂无${label}历史`;
    message = "切换分类或继续复制内容。";
  }

  return (
    <div className="empty-state">
      <div className="empty-title">{title}</div>
      <div className="empty-message">{message}</div>
      {searching ? (
        <button
          type="button"
          className="empty-clear"
          tabIndex={-1}
          onMouseDown={(event) => event.preventDefault()}
          onClick={onClearSearch}
        >
          清除搜索
        </button>
      ) : null}
    </div>
  );
}
