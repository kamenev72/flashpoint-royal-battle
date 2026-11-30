// Lives (FP-066 Q2 default: a battle-local composition of existing DS3 tokens). Rule s1_h2: one
// pip for the one life, two while the player holds a bonus life; a lost life is an empty pip. Shape
// and the word carry the meaning, not colour alone, and the group has one text alternative for
// screen readers.

export function livesText(lives: number, max: number): string {
  if (lives <= 0) return 'Out: no lives left';
  return `${lives} of ${max} ${max === 1 ? 'life' : 'lives'} left`;
}

export function Lives({lives, max}: Readonly<{lives: number; max: 1 | 2}>) {
  const shown = Math.max(0, Math.min(lives, max));
  return <span className="battle-lives" role="img" aria-label={livesText(shown, max)} data-out={shown === 0 ? 'true' : undefined}>
    {Array.from({length: max}, (_, i) => <span key={i} className="battle-life" data-on={i < shown ? 'true' : 'false'} aria-hidden="true"/>)}
    <span className="battle-lives-text" aria-hidden="true">{shown === 0 ? 'OUT' : `${shown}/${max}`}</span>
  </span>;
}
