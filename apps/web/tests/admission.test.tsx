import React from 'react';
import { describe, test, expect, afterEach } from 'vitest';
import { render, screen, cleanup } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Dialog } from 'radix-ui';
import { formatUsdc } from '@flashpoint/client';

afterEach(cleanup);
describe('pinned React/Radix browser foundation', () => {
  test('dialog has accessible name and keyboard close restores trigger focus', async () => {
    const user = userEvent.setup();
    render(<Dialog.Root><Dialog.Trigger>Review</Dialog.Trigger><Dialog.Portal><Dialog.Overlay/><Dialog.Content><Dialog.Title>Purchase review</Dialog.Title><Dialog.Description>{formatUsdc(9_007_199_254_740_993n, 'en')}</Dialog.Description><Dialog.Close>Close</Dialog.Close></Dialog.Content></Dialog.Portal></Dialog.Root>);
    const trigger = screen.getByRole('button', {name: 'Review'});
    await user.click(trigger);
    const dialog = screen.getByRole('dialog', {name: 'Purchase review'});
    const description = document.getElementById(dialog.getAttribute('aria-describedby')!);
    expect(description?.textContent).toBe('9,007,199,254.740993');
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(document.activeElement).toBe(trigger);
  });
});
