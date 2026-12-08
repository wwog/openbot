// 顶部栏：细线返回、标题、更多操作。纯展示，回调由应用层提供。

export interface ConversationHeaderProps {
  title: string;
  canBack: boolean;
  onBack: () => void;
  onMenu?: () => void;
}

export function ConversationHeader({
  title,
  canBack,
  onBack,
  onMenu,
}: ConversationHeaderProps) {
  return (
    <header className="ob-header">
      <button
        type="button"
        className="ob-back"
        aria-label="back"
        disabled={!canBack}
        onClick={onBack}
      >
        ‹
      </button>
      <div className="ob-title">{title}</div>
      <button
        type="button"
        className="ob-header__action"
        aria-label="more"
        disabled={!onMenu}
        onClick={onMenu}
      >
        ⋯
      </button>
    </header>
  );
}
