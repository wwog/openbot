import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { ServerClient, ServerEvent } from '../protocol/server';
import { textFromEvent, useBotSession } from './useBotSession';

function fakeClient(overrides: Partial<ServerClient> = {}): ServerClient {
  return {
    sendMessage: async () => ({ accepted: true }),
    cancel: async () => undefined,
    resolveApproval: async () => undefined,
    subscribe: () => () => undefined,
    ...overrides,
  };
}

describe('textFromEvent', () => {
  it('reads text parts from a durable event', () => {
    expect(textFromEvent({ kind: 'assistant_step', data: { parts: [{ content: 'ok' }] } })).toBe('ok');
  });

  it('returns null for events without visible text', () => {
    expect(textFromEvent({ kind: 'turn_started', data: {} })).toBeNull();
  });
});

describe('useBotSession', () => {
  it('clears pending after a successful send', async () => {
    const { result } = renderHook(() => useBotSession(fakeClient(), 's1'));
    act(() => result.current.setDraft('hello'));
    await act(async () => {
      await result.current.send();
    });
    expect(result.current.messages).toHaveLength(1);
    expect(result.current.messages[0].pending).toBe(false);
    expect(result.current.draft).toBe('');
  });

  it('rolls back the optimistic message and restores the draft on failure', async () => {
    const client = fakeClient({
      sendMessage: async () => {
        throw new Error('offline');
      },
    });
    const { result } = renderHook(() => useBotSession(client, 's1'));
    act(() => result.current.setDraft('hello'));
    await act(async () => {
      await result.current.send();
    });
    expect(result.current.messages).toHaveLength(0);
    expect(result.current.draft).toBe('hello');
    expect(result.current.error).toBe('offline');
  });

  it('projects SSE events once per seq and tracks connection state', async () => {
    let emit: (event: ServerEvent) => void = () => undefined;
    const client = fakeClient({
      subscribe: (_id, onEvent) => {
        emit = onEvent;
        return () => undefined;
      },
    });
    const { result } = renderHook(() => useBotSession(client, 's1'));
    await act(async () => {
      emit({ kind: 'connected' });
      emit({ kind: 'assistant_step', seq: 7, data: { parts: [{ content: 'hi' }] } });
      emit({ kind: 'assistant_step', seq: 7, data: { parts: [{ content: 'hi' }] } });
    });
    await waitFor(() => expect(result.current.messages).toHaveLength(1));
    expect(result.current.connected).toBe(true);
    expect(result.current.messages[0].text).toBe('hi');
  });

  it('forwards cancel and approval decisions to the protocol layer', async () => {
    const cancel = vi.fn(async () => undefined);
    const resolveApproval = vi.fn(async () => undefined);
    const { result } = renderHook(() =>
      useBotSession(fakeClient({ cancel, resolveApproval }), 's1'),
    );
    await act(async () => {
      await result.current.cancel();
      await result.current.resolveApproval('appr_1', 'approve', '42');
    });
    expect(cancel).toHaveBeenCalledOnce();
    expect(resolveApproval).toHaveBeenCalledWith(
      's1',
      'appr_1',
      'approve',
      '42',
    );
  });
});
