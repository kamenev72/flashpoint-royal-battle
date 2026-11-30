import React from 'react';
import { afterEach, expect, test, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { OperationList } from '../src/operations/operation-list';
import { operationFixture } from './fixtures/operations';
afterEach(cleanup);
function openDetails(){for(const summary of screen.getAllByText('Transaction details'))fireEvent.click(summary);}
test('empty journal explains tracking',()=>{
  render(<OperationList records={[]} onTrack={async()=>{}}/>);
  expect(screen.getByText('No operations yet. Saved operation status will appear here.')).toBeTruthy();
});
test.each(['processed','confirmed'] as const)('UNKNOWN retains original %s observation and provisional error',progress=>{
  const record = operationFixture(progress,true);
  render(<OperationList records={[record]} onTrack={async()=>{}}/>);
  openDetails();
  expect(screen.getByLabelText('State').textContent).toBe('UNKNOWN');
  expect(screen.getByLabelText('Progress').textContent).toBe(progress);
  expect(screen.getByLabelText('Commitment').textContent).toBe(progress);
  expect(screen.getByText(/Preliminary error: provisional execution error/)).toBeTruthy();
  expect(screen.getAllByRole('button').map(b=>b.textContent)).toEqual(['Check status']);
});
test('tracking error and pending check preserve the original immutable row',async()=>{
  const record=operationFixture('confirmed',true);
  let reject!: (reason:Error)=>void;
  const onTrack=vi.fn(()=>new Promise<void>((_resolve,fail)=>{reject=fail;}));
  const before=JSON.stringify(record);
  render(<OperationList records={[record]} onTrack={onTrack} errors={{[record.id]:'root read failure'}}/>);
  const button=screen.getByRole('button',{name:'Check status'});
  fireEvent.click(button); fireEvent.click(button);
  expect(onTrack).toHaveBeenCalledTimes(1); expect(onTrack).toHaveBeenCalledWith(record.id);
  expect(button.hasAttribute('disabled')).toBe(true);
  expect(screen.getByText('Could not check the status. Try checking again.').getAttribute('role')).toBe('alert');
  openDetails();
  expect(screen.getByText('root read failure')).toBeTruthy();
  reject(new Error('transient read failure'));
  await waitFor(()=>expect(button.hasAttribute('disabled')).toBe(false));
  expect(screen.getByText('transient read failure')).toBeTruthy();
  expect(screen.getByLabelText('State').textContent).toBe('UNKNOWN');
  expect(screen.getByLabelText('Progress').textContent).toBe('confirmed');
  expect(JSON.stringify(record)).toBe(before);
});
test('unsigned reservation does not invent release or a new purchase action',()=>{
  render(<OperationList records={[operationFixture('reserved',true)]} onTrack={async()=>{}}/>);
  openDetails();
  expect(screen.getByText(/Wallet request is unresolved/)).toBeTruthy();
  expect(screen.getByText(/Start a new operation from the main interface after cancelling in the wallet/)).toBeTruthy();
  expect(screen.getAllByRole('button').map(b=>b.textContent)).toEqual(['Check status']);
});
test('finalized failure separates RPC observation from economic evidence',()=>{
  render(<OperationList records={[operationFixture('failed')]} onTrack={async()=>{}}/>);
  expect(screen.getByRole('alert').textContent).toBe('This transaction failed.');
  openDetails();
  expect(screen.getByLabelText('State').textContent).toBe('failed');
  expect(screen.getByText(/Execution error: synthetic execution failure/)).toBeTruthy();
  expect(screen.getByText(/Observation from one RPC/)).toBeTruthy();
  expect(screen.getByText(/Economic outcome requires verified/)).toBeTruthy();
});
test('invalid record is refused before row rendering',()=>{
  const record={...operationFixture('reserved'),progress:'confirmed'};
  expect(()=>render(<OperationList records={[record as never]} onTrack={async()=>{}}/>)).toThrow('invalid journal operation');
});
test('multiple rows keep their own labels and tracking action',()=>{
  const first=operationFixture('signed');
  const second={...operationFixture('confirmed',true),id:'second-synthetic-operation',scope:'second-synthetic-scope'};
  render(<OperationList records={[first,second]} onTrack={async()=>{}}/>);
  openDetails();
  const rows=screen.getAllByRole('listitem');
  expect(within(rows[0]).getByLabelText('Progress').textContent).toBe('signed');
  expect(within(rows[1]).getByLabelText('Progress').textContent).toBe('confirmed');
});
