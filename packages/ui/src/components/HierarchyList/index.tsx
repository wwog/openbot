// 层级导航列表：depth=1 的条目缩进显示，全部为受控 props。

import type { NavItem } from '../../types';

export interface HierarchyListProps {
  items: NavItem[];
  activeId?: string;
  onSelect: (id: string) => void;
}

export function HierarchyList({ items, activeId, onSelect }: HierarchyListProps) {
  return (
    <div className="ob-list" role="list">
      {items.map((item) => (
        <button
          key={item.id}
          type="button"
          role="listitem"
          className="ob-list__item"
          data-depth={item.depth}
          data-active={item.id === activeId}
          onClick={() => onSelect(item.id)}
        >
          {item.label}
        </button>
      ))}
    </div>
  );
}
