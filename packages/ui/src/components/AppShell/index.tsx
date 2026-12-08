// 双栏/单栏外壳：紧凑布局下左导航不单独占位，由应用层作为路由栈根帧渲染。

import type { ReactNode } from 'react';

export interface AppShellProps {
  compact: boolean;
  sidebar?: ReactNode;
  children: ReactNode;
}

export function AppShell({ compact, sidebar, children }: AppShellProps) {
  return (
    <div className={`ob-shell${compact ? ' ob-shell--compact' : ''}`}>
      {compact ? null : sidebar}
      <main className="ob-main">{children}</main>
    </div>
  );
}
