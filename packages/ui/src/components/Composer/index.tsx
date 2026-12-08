// 输入区：左侧「+」与右侧圆形按钮，值完全由应用层 Hook 控制。

export interface ComposerProps {
  value: string;
  placeholder?: string;
  disabled?: boolean;
  onChange: (value: string) => void;
  onSubmit: () => void;
  onAttach?: () => void;
}

export function Composer({
  value,
  placeholder = '输入消息',
  disabled = false,
  onChange,
  onSubmit,
  onAttach,
}: ComposerProps) {
  return (
    <form
      className="ob-composer"
      onSubmit={(event) => {
        event.preventDefault();
        if (!disabled && value.trim().length > 0) onSubmit();
      }}
    >
      <button
        type="button"
        className="ob-icon-btn"
        aria-label="attach"
        disabled={disabled}
        onClick={onAttach}
      >
        +
      </button>
      <input
        className="ob-composer__input"
        value={value}
        placeholder={placeholder}
        disabled={disabled}
        onChange={(event) => onChange(event.target.value)}
      />
      <button type="submit" className="ob-icon-btn" aria-label="send" disabled={disabled}>
        ↑
      </button>
    </form>
  );
}
