/** Production has no comment endpoint; this tab never creates synthetic activity, inputs or posting controls. */
export function MarketComments() {
 return <section className="market-comments" aria-label="Market comments">
  <h2 className="ui-visually-hidden">Comments</h2>
  <p className="market-comments-state" role="status">Comments are not available yet.</p>
  <div className="market-comments-composer" aria-hidden="true"><span className="dt-avatar"/><span className="market-comments-field">Comments are unavailable</span><span className="market-comments-post">Post</span></div>
 </section>;
}
