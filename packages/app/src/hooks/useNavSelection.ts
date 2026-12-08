// 左侧导航的选中项与 tab 状态；应用层不保留任何本地 UI 状态。

import { useCallback, useState } from 'react';
import type { NavItem, NavTab } from '@openbot/ui';

export interface NavSelection {
  activeId: string;
  activeTab: NavTab;
  select: (id: string) => NavItem | undefined;
  changeTab: (tab: NavTab) => void;
}

export function useNavSelection(items: NavItem[]): NavSelection {
  const [activeId, setActiveId] = useState(items[0]?.id ?? '');
  const [activeTab, setActiveTab] = useState<NavTab>('chats');

  const select = useCallback(
    (id: string) => {
      setActiveId(id);
      return items.find((item) => item.id === id);
    },
    [items],
  );

  const changeTab = useCallback((tab: NavTab) => setActiveTab(tab), []);

  return { activeId, activeTab, select, changeTab };
}
