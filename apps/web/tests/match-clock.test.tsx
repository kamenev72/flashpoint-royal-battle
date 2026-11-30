import {afterEach,expect,test,vi} from 'vitest';
import {cleanup,render,screen,act} from '@testing-library/react';
import {MatchClock} from '../src/home/match-clock';
afterEach(()=>{cleanup();vi.useRealTimers();});
const observed={period:'second_half' as const,clock_ms:'3300123',score:[1,0],timeline:[],var_active:false,healthy:true};
const props={match:observed,freshness:'fresh' as const,finalized:true,ageMs:'0',replay:false};
test('source minute has no invented seconds or local tick',()=>{
 vi.useFakeTimers();render(<MatchClock {...props}/>);expect(screen.getByLabelText('Current minute').textContent).toBe('55′');expect(screen.getByText('Observed minute')).toBeTruthy();expect(screen.queryByText('55:00')).toBeNull();
 act(()=>vi.advanceTimersByTime(120000));expect(screen.getByLabelText('Current minute').textContent).toBe('55′');
});
test.each([['half_time','Half-time'],['full_time','Full-time']] as const)('verified terminal %s does not wait for clock',(period,label)=>{
 render(<MatchClock {...props} match={{...observed,period}}/>);expect(screen.getByLabelText('Current minute').textContent).toBe(label);expect(screen.queryByText('Waiting for match clock')).toBeNull();
});
test('stale paused replay and unknown age remain independently visible',()=>{
 render(<MatchClock {...props} freshness="stale" ageMs={null} replay match={{...observed,var_active:true}}/>);
 for(const text of ['Replay','Paused · VAR','Stale source','Source age unknown'])expect(screen.getByText(text)).toBeTruthy();expect(screen.queryByText('LIVE')).toBeNull();
});
test('missing clock does not fabricate minute or countdown',()=>{render(<MatchClock {...props} match={{...observed,clock_ms:null}}/>);expect(screen.getByLabelText('Current minute').textContent).toBe('Waiting for match clock');expect(screen.queryByText('55′')).toBeNull();});
test('replay never presents the archived observation as LIVE',()=>{render(<MatchClock {...props} replay/>);expect(screen.getByText('Replay')).toBeTruthy();expect(screen.queryByText('LIVE')).toBeNull();expect(screen.getByLabelText('Current minute').textContent).toBe('55′');});
test.each([['fresh',true,true],['fresh',false,false],['stale',true,false],['unknown',true,false]] as const)('standalone clock retains freshness/finality guard %s %s',(freshness,finalized,live)=>{render(<MatchClock {...props} freshness={freshness} finalized={finalized}/>);expect(screen.queryByText('LIVE')!==null).toBe(live);});
test('DS3.3 plate reads minute and period; precision stays announced without a visual service line',()=>{
 render(<MatchClock {...props}/>);const group=screen.getByRole('group',{name:'Match clock'});
 expect(group.getAttribute('data-state')).toBe('live');expect(group.querySelector('.match-clock-plate')?.textContent).toBe('55′2nd halfLIVEObserved minute');
 expect(screen.getByText('Observed minute').className).toContain('ui-visually-hidden');expect(group.querySelector('.match-clock-indicators')).toBeNull();
});
test('non-live qualifiers stay visible on their own line and never show the live state',()=>{
 render(<MatchClock {...props} replay freshness="stale"/>);const group=screen.getByRole('group',{name:'Match clock'});
 expect(group.getAttribute('data-state')).toBe('replay');expect(group.querySelector('.match-clock-plate')?.textContent).toContain('Replay');expect(group.querySelector('.match-clock-indicators')?.textContent).toBe('Stale source');expect(screen.queryByText('LIVE')).toBeNull();
});
