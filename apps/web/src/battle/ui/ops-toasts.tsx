// Operation results as toasts (components/ui/toast.tsx, Radix: a polite region, F8 to focus).
// Only settled operations are announced: pending is shown on the button that sent it. A refusal
// names the program error in plain words and stays until dismissed (a confirmation times out).
import {useEffect, useRef, useState} from 'react';
import {Toast, ToastClose, ToastDescription, ToastTitle} from '../../components/ui/toast';
import {battleCopy as copy} from '../copy';
import type {OpView} from '../source/types';

export function errorText(code: string | null): string {
  return code === null ? '' : copy.errors[code] ?? copy.errorUnknown(code);
}

type Notice = Readonly<{key: string; op: OpView; detail: string}>;

/** Toasts for operations that became confirmed or failed after mount. `pickLabel` names a pick's outcome. */
export function OpsToasts({ops, pickLabel}: Readonly<{ops: readonly OpView[]; pickLabel: (round: number, outcome: number) => string}>) {
  const seen = useRef(new Map<string, OpView['status']>());
  const [notices, setNotices] = useState<readonly Notice[]>([]);
  useEffect(() => {
    const fresh: Notice[] = [];
    for (const op of ops) {
      const before = seen.current.get(op.id);
      seen.current.set(op.id, op.status);
      if (op.status === 'pending' || before === op.status) continue;
      const pick = op.action === 'pick' && op.round !== null && op.outcome !== null ? copy.ops.pickDetail(op.round, pickLabel(op.round, op.outcome)) : '';
      const detail = [pick, op.status === 'failed' ? errorText(op.error) : ''].filter(Boolean).join(' · ');
      fresh.push({key: `${op.id}:${op.status}`, op, detail});
    }
    if (fresh.length) setNotices(current => [...current, ...fresh]);
  }, [ops, pickLabel]);
  return <>{notices.map(n => <Toast key={n.key} type={n.op.status === 'failed' ? 'foreground' : 'background'} duration={n.op.status === 'failed' ? Infinity : undefined} className="battle-toast" data-status={n.op.status}
    onOpenChange={open => {
      if (!open) setNotices(current => current.filter(x => x.key !== n.key));
    }}>
    <ToastTitle className="battle-toast-title">{n.op.status === 'failed' ? copy.ops.failed[n.op.action] : copy.ops.confirmed[n.op.action]}</ToastTitle>
    {n.detail ? <ToastDescription>{n.detail}</ToastDescription> : null}
    <ToastClose className="battle-toast-close" aria-label={copy.ops.dismiss}>×</ToastClose>
  </Toast>)}</>;
}
