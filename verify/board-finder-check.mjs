// Property & ranking check for design/board-finder.js (`filterSteps`).
import assert from 'node:assert/strict';
import { filterSteps } from '../design/board-finder.js';

function makeItem(id, journey, row, title, note) {
  return {
    id,
    journey,
    title,
    note,
    idLower: id.toLowerCase(),
    titleLower: title.toLowerCase(),
    journeyLower: journey.toLowerCase(),
    rowLower: row.toLowerCase(),
    haystack: `${id} ${journey} ${row} ${title} ${note}`.toLowerCase(),
  };
}

const FIXTURE = [
  makeItem('1.1', '1 First run', 'Set up in three steps', 'Welcome', 'The first page lets people try the browser.'),
  makeItem('2C.1', '2 Browse a page', 'Download a file', 'Start a download', 'A file saved from a page shows in the sidebar.'),
  makeItem('2C.2', '2 Browse a page', 'Download a file', 'Show in Finder', 'Opens the saved file in Finder.'),
  makeItem('3.5', '3 Work with tabs', 'Open, find, arrange and close', "The tab's menu", 'Everything one tab can do: pin, keep, move, split, mute, close.'),
  makeItem('4.1', '4 Split view', 'Read two pages side by side', 'Drag a tab out', 'A tab dragged out of the sidebar can go beside the page on screen.'),
  makeItem('4.2', '4 Split view', 'Read two pages side by side', 'Pick a side', 'The half it will take shows where it lands.'),
  makeItem('5A.1', '5 Spaces', 'Spaces from the command bar', 'Search first, then Spaces', 'Open the command bar.'),
  makeItem('5A.2', '5 Spaces', 'Spaces from the command bar', 'Switch Space', 'Jump between Spaces.'),
  makeItem('7.1', '7 Private browsing', 'Browse without leaving a trace', 'A private Space', 'The whole window turns dark.'),
  makeItem('7.5', '7 Private browsing', 'Browse without leaving a trace', 'Downloads stay', 'A file saved in private is on the Mac for good.'),
];

const snap = JSON.stringify(FIXTURE);

// 1. Empty query respects limit and reports full total
const empty = filterSteps(FIXTURE, '', 4);
assert.equal(empty.total, FIXTURE.length);
assert.equal(empty.items.length, 4);
assert.deepEqual(empty.items.map(i => i.id), ['1.1', '2C.1', '2C.2', '3.5']);

// 2. Exact ID beats prefix/body matches
const exact = filterSteps(FIXTURE, '5A.2', 20);
assert.equal(exact.items[0].id, '5A.2');
assert.equal(exact.total, 1);

// 3. ID prefix ranks ahead of non-ID matches
const idPref = filterSteps(FIXTURE, '5a', 20);
assert.deepEqual(idPref.items.map(i => i.id), ['5A.1', '5A.2']);

// 4. Journey name match ("split view", "split") puts opening step 4.1 ahead of body-only 3.5
const splitView = filterSteps(FIXTURE, 'split view', 20);
assert.equal(splitView.total, 2);
assert.equal(splitView.items[0].id, '4.1');
const splitWord = filterSteps(FIXTURE, 'split', 20);
assert.equal(splitWord.items[0].id, '4.1');

// 5. Sub-path row match ("download") puts 2C.1 ahead of 7.5 (Private browsing)
const dl = filterSteps(FIXTURE, 'download', 20);
assert.equal(dl.items[0].id, '2C.1');
assert.ok(dl.items.some(i => i.id === '7.5'));

// 6. Multi-term AND filtering + case insensitivity
const multi = filterSteps(FIXTURE, 'PRIVATE dark', 20);
assert.deepEqual(multi.items.map(i => i.id), ['7.1']);

// 7. No match returns empty array and total 0
const none = filterSteps(FIXTURE, 'nonexistent-xyz', 20);
assert.deepEqual(none, { items: [], total: 0 });

// 8. Limit cap never exceeds limit while total stays truthful
const capped = filterSteps(FIXTURE, 'a', 2);
assert.equal(capped.items.length, 2);
assert.ok(capped.total > 2);

// 9. Input array is never mutated
assert.equal(JSON.stringify(FIXTURE), snap);

console.log('PASS board-finder-rank: 9 property checks passed over 10-step multi-journey fixture');
