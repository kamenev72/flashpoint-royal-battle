import {cleanup,render,screen} from '@testing-library/react';
import {afterEach,expect,test,vi} from 'vitest';
import {MarketComments} from '../src/markets/market-comments';
afterEach(cleanup);
test('production comments are honestly unavailable without fake messages or publication',()=>{
 const fetch=vi.spyOn(globalThis,'fetch');render(<MarketComments/>);
 expect(screen.getByText(/Comments are not available yet/)).toBeTruthy();
 expect(screen.queryByRole('textbox')).toBeNull();expect(screen.queryByRole('button')).toBeNull();
 expect(fetch).not.toHaveBeenCalled();fetch.mockRestore();
});

test('DS3.3 comments shell is decorative: the composer look is hidden from assistive tech and nothing can be typed or posted',()=>{
 const fetch=vi.spyOn(globalThis,'fetch');const {container}=render(<MarketComments/>);
 const composer=container.querySelector('.market-comments-composer')!;
 expect(composer.getAttribute('aria-hidden')).toBe('true');expect(composer.textContent).toContain('Comments are unavailable');
 expect(container.querySelectorAll('input,textarea,button,select,[contenteditable],[tabindex]')).toHaveLength(0);
 expect(screen.getByRole('status').textContent).toBe('Comments are not available yet.');expect(screen.queryByRole('article')).toBeNull();expect(screen.queryByRole('listitem')).toBeNull();
 expect(fetch).not.toHaveBeenCalled();fetch.mockRestore();
});
