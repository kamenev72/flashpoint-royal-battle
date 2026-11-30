// Journal bytes the page carries. The owners keep the files (the SDK: clients/ts/src/battle/journal/
// journals; FP-065's keeper runner: tools/battle/journals); they are imported raw, byte for byte, so
// sha256(text) can be compared with Battle.match_id.
// Static import instead of a fetched copy: the MODEL source needs the journal synchronously at
// start, there is no extra request that could fail or be swapped, and the bundle stays the single
// published artifact (journals of about 1 KB each). Step 6 publishes the raw files next to the page
// for outside verification.
import engArg from '../../../../clients/ts/src/battle/journal/journals/eng-arg.json?raw';
import fp039 from '../../../../clients/ts/src/battle/journal/journals/fp039.json?raw';
import fp065Localhost from '../../../../tools/battle/journals/fp065-localhost.json?raw';
import {journalSha256, parseJournal} from '@flashpoint/client/battle/journal';
import {createJournalView, type JournalView} from './model/journal-view';

/** The default MODEL match: the FP039 scripted match, labelled as scripted MODEL. */
export const MODEL_JOURNAL = Object.freeze({id: 'fp039', text: fp039});

/**
 * Journals a devnet battle may name in match_id: the synthetic journal of the devnet battles of
 * 20 Nov 2026 (reports/battle/devnet-runs.md), the England v Argentina journal of the demo battle and
 * the MODEL match.
 */
export const KNOWN_JOURNALS: readonly Readonly<{id: string; text: string}>[] = Object.freeze([
  Object.freeze({id: 'fp065-localhost', text: fp065Localhost}),
  Object.freeze({id: 'eng-arg', text: engArg}),
  MODEL_JOURNAL,
]);

/**
 * The known journal whose sha256 is `matchIdHex`, viewed with the battle's own window and margin;
 * null when the battle names none of them (the screen then labels rounds from the chain alone).
 */
export async function journalForMatch(matchIdHex: string, params: Readonly<{window_s: number; delta_s: number}>): Promise<JournalView | null> {
  for (const known of KNOWN_JOURNALS) {
    const sha = await journalSha256(known.text);
    if (sha !== matchIdHex) continue;
    const parsed = parseJournal(known.text);
    return parsed.ok ? createJournalView(parsed.journal, sha, params) : null;
  }
  return null;
}
