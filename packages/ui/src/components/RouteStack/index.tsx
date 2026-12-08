// 右侧路由栈：层级由数组顺序推导，新帧从右入、旧帧向左叠加。
// 只改 transform/opacity，帧绝对定位，不触发 layout；退出帧由应用层标记。

import type { CSSProperties, ReactNode } from 'react';
import type { RouteFrame } from '../../types';

export interface RouteStackProps {
  frames: RouteFrame[];
  renderFrame: (frame: RouteFrame, index: number) => ReactNode;
}

export function RouteStack({ frames, renderFrame }: RouteStackProps) {
  return (
    <div className="ob-stack">
      {frames.map((frame, index) => {
        const depth = frames.length - 1 - index;
        const style = {
          '--ob-x': `${-24 * depth}px`,
          '--ob-opacity': Math.max(0.35, 1 - depth * 0.3),
        } as CSSProperties;
        return (
          <div
            key={frame.id}
            className="ob-frame"
            style={style}
            data-top={depth === 0 && frame.exiting !== true}
            data-exiting={frame.exiting === true}
            aria-hidden={depth > 0}
          >
            <div className="ob-frame__body">{renderFrame(frame, index)}</div>
          </div>
        );
      })}
    </div>
  );
}
