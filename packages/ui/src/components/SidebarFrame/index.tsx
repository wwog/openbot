// 左侧导航外框：标题圆点 + 层级列表 + 底部三 tab。纯展示，状态由应用层传入。

import type { NavItem, NavTab } from '../../types';
import { HierarchyList } from '../HierarchyList/index';

export interface SidebarFrameProps {
  title: string;
  items: NavItem[];
  activeId?: string;
  activeTab: NavTab;
  onSelect: (id: string) => void;
  onTabChange: (tab: NavTab) => void;
}

const TABS: { id: NavTab; label: string }[] = [
  { id: 'bot', label: 'bot' },
  { id: 'ses', label: 'ses' },
  { id: 'set', label: 'set' },
];

export function SidebarFrame({
  title,
  items,
  activeId,
  activeTab,
  onSelect,
  onTabChange,
}: SidebarFrameProps) {
  return (
    <aside className="ob-sidebar">
      <div className="ob-sidebar__head">
        <span>{title}</span>
        <span className="ob-dots" aria-hidden="true">
          <span className="ob-dot" />
          <span className="ob-dot" />
        </span>
      </div>
      <HierarchyList items={items} activeId={activeId} onSelect={onSelect} />
      <nav className="ob-tabs" aria-label="navigation tabs">
        {TABS.map((tab) => (
          <button
            key={tab.id}
            type="button"
            className="ob-tab"
            data-active={tab.id === activeTab}
            onClick={() => onTabChange(tab.id)}
          >
            {tab.label}
          </button>
        ))}
      </nav>
    </aside>
  );
}
