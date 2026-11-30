/** ReplayGoalPreview: MODEL-only goal replay orchestration (DS3.4 Timeline strike). */
import {readFileSync} from 'node:fs';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {act,cleanup,fireEvent,render,screen} from '@testing-library/react';
import type {MarketsProjection} from '@flashpoint/client';
import type {MatchStrike} from '../src/markets/match-timeline';
import {ReplayGoalPreview,REPLAY_GOAL_TIMING,replayableGoal} from '../src/home/replay-goal';

type Match=NonNullable<MarketsProjection['match']>;
let css:HTMLStyleElement;
beforeEach(()=>{css=document.createElement('style');css.textContent=readFileSync('src/styles/tokens.css','utf8');document.head.append(css);});
afterEach(()=>{cleanup();css.remove();vi.unstubAllGlobals();vi.useRealTimers();});
const reduced=(value:boolean)=>vi.stubGlobal('matchMedia',()=>({matches:value,addEventListener(){},removeEventListener(){}}));
const match=(change:Partial<Match>={}):Match=>({period:'second_half',clock_ms:'3480000',score:[1,2],healthy:true,var_active:false,timeline:[{side:1,period:1,clock_ms:'1380000',confirmed:true,valid:true},{side:2,period:1,clock_ms:'2340000',confirmed:true,valid:true},{side:2,period:2,clock_ms:'3120000',confirmed:true,valid:true}],...change});
const seen:(MatchStrike|null)[]=[];
function view(m:Match|undefined){
 return render(<ReplayGoalPreview match={m}>{({trigger,strike})=>{seen.push(strike);return <section>
  <div className="ds3-score-stage"><p className="match-score ds3-score-value" aria-label="Current score"><span>{m?.score[0]}</span><span> – </span><span>{m?.score[1]}</span></p></div>
  <div>{trigger}</div><p data-testid="strike">{strike?`${strike.goalIndex}`:'none'}</p>
 </section>;}}</ReplayGoalPreview>);
}

test('replays the latest valid goal only when the timeline matches the shown score',()=>{
 expect(replayableGoal(match())).toEqual({goalIndex:2,side:1,previous:1,next:2,minute:'52′'});
 expect(replayableGoal(match({score:[1,3]}))).toBeNull();
 expect(replayableGoal(match({timeline:[]}))).toBeNull();
 expect(replayableGoal(match({timeline:[...match().timeline,{side:1,period:2,clock_ms:'3300000',confirmed:true,valid:false}]}))?.goalIndex).toBe(2);
 expect(replayableGoal(undefined)).toBeNull();
});

test('sequence: MODEL score change at once, strike after 300 ms, everything cleared at the end with focus on the trigger',()=>{
 vi.useFakeTimers();reduced(false);seen.length=0;
 view(match());
 const button=screen.getByRole('button',{name:'Model preview: replay goal'});button.focus();fireEvent.click(button);
 expect(document.querySelector('.replay-goal-score')?.textContent).toContain('MODEL · Score change preview');
 expect(document.querySelector('.replay-goal')?.getAttribute('data-replay-side')).toBe('1');
 expect(screen.getByTestId('strike').textContent).toBe('none');
 expect(screen.getByRole('status').textContent).toContain('replaying the 52′ goal');
 act(()=>{vi.advanceTimersByTime(REPLAY_GOAL_TIMING.strikeMs);});
 expect(screen.getByTestId('strike').textContent).toBe('2');
 fireEvent.click(button);expect(screen.getByTestId('strike').textContent).toBe('2');
 act(()=>{vi.advanceTimersByTime(REPLAY_GOAL_TIMING.totalMs);});
 expect(screen.getByTestId('strike').textContent).toBe('none');expect(document.querySelector('.replay-goal-score')).toBeNull();
 expect(document.querySelector('.replay-goal')?.hasAttribute('data-replay-side')).toBe(false);
 expect(screen.getByLabelText('Current score').textContent).toBe('1 – 2');expect(document.activeElement).toBe(button);
});

test('each replay uses a new strike key so the timeline plays it once more',()=>{
 vi.useFakeTimers();reduced(false);seen.length=0;
 view(match());const button=screen.getByRole('button',{name:'Model preview: replay goal'});
 fireEvent.click(button);act(()=>{vi.advanceTimersByTime(REPLAY_GOAL_TIMING.strikeMs);});const first=seen.filter(Boolean).at(-1)!.key;
 act(()=>{vi.advanceTimersByTime(REPLAY_GOAL_TIMING.totalMs);vi.advanceTimersByTime(5);});
 fireEvent.click(button);act(()=>{vi.advanceTimersByTime(REPLAY_GOAL_TIMING.strikeMs);});
 expect(seen.filter(Boolean).at(-1)!.key).not.toBe(first);
});

test('Escape stops the preview and returns focus to the trigger',()=>{
 vi.useFakeTimers();reduced(false);
 view(match());const button=screen.getByRole('button',{name:'Model preview: replay goal'});
 fireEvent.click(button);act(()=>{vi.advanceTimersByTime(REPLAY_GOAL_TIMING.strikeMs);});
 (document.activeElement as HTMLElement|null)?.blur();
 fireEvent.keyDown(button,{key:'Escape'});
 expect(screen.getByTestId('strike').textContent).toBe('none');expect(document.querySelector('.replay-goal-score')).toBeNull();
 expect(document.activeElement).toBe(button);
});

test('reduced motion: no score motion and no strike, the final state stays and is announced',()=>{
 vi.useFakeTimers();reduced(true);
 view(match());fireEvent.click(screen.getByRole('button',{name:'Model preview: replay goal'}));
 act(()=>{vi.advanceTimersByTime(REPLAY_GOAL_TIMING.totalMs);});
 expect(document.querySelector('.replay-goal-score')).toBeNull();expect(screen.getByTestId('strike').textContent).toBe('none');
 expect(screen.getByRole('status').textContent).toContain('final state');expect(screen.getByLabelText('Current score').textContent).toBe('1 – 2');
});

test('without a replayable goal the trigger is disabled and nothing plays',()=>{
 reduced(false);
 view(match({timeline:[],score:[0,0]}));
 const button=screen.getByRole('button',{name:'Model preview: replay goal'});
 expect(button.getAttribute('aria-disabled')).toBe('true');fireEvent.click(button);
 expect(document.querySelector('.replay-goal-score')).toBeNull();expect(screen.getByTestId('strike').textContent).toBe('none');
});
