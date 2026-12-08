// 顶部栏：返回箭头 + 标题条 + 三点菜单。纯展示，回调由应用层提供。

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
        ←
      </button>
      <div className="ob-title">{title}</div>
      <div className="ob-dots ob-menu" aria-hidden="true">
        <span className="ob-dot" />
        <span className="ob-dot" />
        <span className="ob-dot" />
      </div>
      {onMenu ? (
        <button type="button" className="ob-icon-btn" aria-label="menu" onClick={onMenu} />
      ) : null}
    </header>
  );
}
