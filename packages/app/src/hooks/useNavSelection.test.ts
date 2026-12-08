import { act, renderHook } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { useNavSelection } from './useNavSelection';

const items = [
  { id: 'team', label: 'Bot 团队', depth: 0 },
  { id: 'design', label: 'UI Design', depth: 0 },
] as const;

describe('useNavSelection', () => {
  it('starts on the first item and the chats tab', () => {
    const { result } = renderHook(() => useNavSelection([...items]));
    expect(result.current.activeId).toBe('team');
    expect(result.current.activeTab).toBe('chats');
  });

  it('returns the selected item and switches tabs', () => {
    const { result } = renderHook(() => useNavSelection([...items]));
    let selected: unknown;
    act(() => {
      selected = result.current.select('design');
      result.current.changeTab('projects');
    });
    expect(selected).toEqual({ id: 'design', label: 'UI Design', depth: 0 });
    expect(result.current.activeId).toBe('design');
    expect(result.current.activeTab).toBe('projects');
  });

  it('handles an empty item list', () => {
    const { result } = renderHook(() => useNavSelection([]));
    expect(result.current.activeId).toBe('');
  });
});
