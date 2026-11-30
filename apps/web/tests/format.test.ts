import {expect,test} from 'vitest';
import {formatUsd,formatUsdExact2,formatUsdEstimate,formatShares,formatSharesQ64,shortAddress,roiPercent,minuteLabel,walletLabel,formatChange,formatRatio,formatPriceQ64} from '../src/display/format';

test('exact debits retain micro units and u64 precision without rounding',()=>{
  expect(formatUsd(0n)).toBe('$0');
  expect(formatUsd(1n)).toBe('$0.000001');
  expect(formatUsd(1_230_000n)).toBe('$1.23');
  expect(formatUsd(9_007_199_254_740_993n)).toBe('$9,007,199,254.740993');
  expect(formatUsd((1n<<64n)-1n)).toBe('$18,446,744,073,709.551615');
  expect(formatUsd(-1n)).toBe('-$0.000001');
  expect(formatUsd(null)).toBe('Unknown');
});
test('only estimates round and are visibly approximate, including a carry',()=>{
  expect(formatUsdEstimate(1_234_999n)).toBe('≈ $1.23');
  expect(formatUsdEstimate(1_235_000n)).toBe('≈ $1.24');
  expect(formatUsdEstimate(999_999n)).toBe('≈ $1.00');
  expect(formatUsdEstimate(-999_999n)).toBe('≈ -$1.00');
  expect(formatUsdEstimate(null)).toBe('Unknown');
});
test('Q64 shares use exact BigInt rational arithmetic and truncate display digits',()=>{
  expect(formatSharesQ64(1n,64)).toBe('0.0000000000000000000542101086242752217003726400434970855712890625');
  expect(formatShares((1n<<128n)-1n,64)).toBe('18,446,744,073,709,551,615.9999999999999999999457898913757247782996273599565029144287109375');
  expect(formatShares((3n<<63n),2)).toBe('1.5');
  expect(formatShares((1n<<64n)-1n,2)).toBe('0.99');
  expect(formatShares(null)).toBe('Unknown');
  expect(()=>formatShares(-1n)).toThrow();
  expect(()=>formatShares(1n<<128n)).toThrow();
  expect(()=>formatShares(1n,65)).toThrow();
});
test('ROI keeps unknown denominators distinct from zero and large ratios exact',()=>{
  expect(roiPercent(0n,1n)).toBe('0%');
  expect(roiPercent(1n,3n)).toBe('+33.3%');
  expect(roiPercent(-1n,3n)).toBe('−33.3%');
  expect(roiPercent(9_007_199_254_740_993n,9_007_199_254_740_993n)).toBe('+100%');
  expect(roiPercent(1n,0n)).toBe('Unknown');
  expect(roiPercent(null,1n)).toBe('Unknown');
  expect(roiPercent(1n,null)).toBe('Unknown');
});
test('addresses retain short identities and shorten only long display labels',()=>{
  expect(shortAddress('abc')).toBe('abc');
  expect(shortAddress('1234567890abcdef')).toBe('1234…cdef');
});
test('minute labels validate absolute match milliseconds without adding a second half offset',()=>{
  expect(minuteLabel('4000','first_half')).toBe('0′');
  expect(minuteLabel('3300000','first_half')).toBe('45+10′');
  expect(minuteLabel('3300000','second_half')).toBe('55′');
  expect(minuteLabel('5460000',2)).toBe('90+1′');
  for(const clock of [null,'01','NaN','-1','18446744073709551616']) expect(minuteLabel(clock,1)).toBe('Unknown');
  expect(minuteLabel('0',null)).toBe('Unknown');
});
test('wallet labels expand colliding suffixes without changing canonical identity',()=>{
 const first='AAAAAA123456',second='BBBBBB123456';
 expect(walletLabel(first)).toBe('…123456');
 expect(walletLabel(first,null,[first,second])).toBe('…AA123456');
 expect(walletLabel(first,'Named',[first,second])).toBe('Named');
 expect(walletLabel(first,'  ')).toBe('…123456');
 expect(walletLabel(first,'<script>')).toBe('<script>');
 expect(walletLabel(first,'bad\nname')).toBe('…123456');
});
test('indicative change preserves tiny signed gain/loss and exact ratio',()=>{
 expect(formatChange({numerator:'1',denominator:'10000000'})).toEqual({text:'Gain <0.1%',sign:'positive',exact:'1/10000000'});
 expect(formatChange({numerator:'-1',denominator:'10000000'})).toEqual({text:'Loss <0.1%',sign:'negative',exact:'-1/10000000'});
 expect(formatChange({numerator:'0',denominator:'10000000'}).text).toBe('0%');
 expect(formatChange(null).text).toBe('Unavailable');
 expect(formatRatio({numerator:'3',denominator:'2'})).toBe('1.5× (3/2)');
 expect(formatPriceQ64(2n<<64n)).toBe('2 USDC / 1K tokens');
});

test('formatUsdExact2_pads_without_rounding_and_uses_true_minus',()=>{
 expect(formatUsdExact2(76_600_000n)).toBe('$76.60');expect(formatUsdExact2(18_000_000n)).toBe('$18.00');
 expect(formatUsdExact2(1_000_001n)).toBe('$1.000001');expect(formatUsdExact2(-13_550_000n,true)).toBe('−$13.55');
 expect(formatUsdExact2(405_780_000n,true)).toBe('+$405.78');expect(formatUsdExact2(0n,true)).toBe('$0.00');expect(formatUsdExact2(null)).toBe('Unknown');
 expect(formatUsdExact2(1_234_567_890_000n)).toBe('$1,234,567.89');
});
