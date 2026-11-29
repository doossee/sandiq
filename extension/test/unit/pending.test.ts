import { test } from 'node:test';
import assert from 'node:assert/strict';
import { PendingSaves, type Offer } from '../../src/lib/pending.ts';

function clock(start = 1_000_000) {
  let t = start;
  return { now: () => t, advance: (ms: number) => (t += ms) };
}

const offerNew = async (): Promise<Offer | null> => ({ kind: 'new' });

test('shown again on page load within 30 s, decision possible for longer', async () => {
  const c = clock();
  const ps = new PendingSaves({ now: c.now });
  const p = ps.add(7, { url: 'https://news.ycombinator.com/login', username: 'pg', password: 'x' }, offerNew);
  assert.deepEqual(await p.check, { kind: 'new' });
  assert.equal(ps.forPageLoad(7), p);
  c.advance(29_000);
  assert.equal(ps.forPageLoad(7), p);
  c.advance(2_000);
  assert.equal(ps.forPageLoad(7), undefined, 'not shown on pages loaded later than 30 s');
  assert.equal(ps.get(7), p, 'but a bar already on screen can still save');
  c.advance(180_000);
  assert.equal(ps.get(7), undefined);
  assert.equal(p.password, '', 'expired credentials are dropped');
});

test('take needs the current token and removes the entry', async () => {
  const ps = new PendingSaves();
  const p = ps.add(1, { url: 'u', username: 'a', password: 'b' }, offerNew);
  assert.equal(ps.take(1, 'wrong'), undefined);
  assert.equal(ps.take(2, p.token), undefined);
  const t = ps.take(1, p.token)!;
  assert.equal(t.password, 'b', 'credentials stay usable for the save');
  assert.equal(ps.get(1), undefined);
  assert.equal(ps.take(1, p.token), undefined, 'one decision only');
  PendingSaves.wipe(t);
  assert.equal(t.password, '');
});

test('a new submit replaces the old one; duplicates are recognised', () => {
  const c = clock();
  const ps = new PendingSaves({ now: c.now });
  const a = ps.add(1, { url: 'u', username: 'a', password: 'p1' }, offerNew);
  assert.ok(ps.isDuplicate(1, 'u', 'a', 'p1'));
  assert.ok(!ps.isDuplicate(1, 'u', 'a', 'p2'));
  assert.ok(!ps.isDuplicate(2, 'u', 'a', 'p1'));
  c.advance(6_000);
  assert.ok(!ps.isDuplicate(1, 'u', 'a', 'p1'), 'a later identical submit counts again');
  const b = ps.add(1, { url: 'u', username: 'a', password: 'p2' }, offerNew);
  assert.notEqual(a.token, b.token);
  assert.equal(a.password, '', 'the replaced one is dropped');
  assert.equal(ps.size(), 1);
});

test('restore after a failed save keeps the original deadline', () => {
  const c = clock();
  const ps = new PendingSaves({ now: c.now });
  const p = ps.add(1, { url: 'u', username: 'a', password: 'b' }, offerNew);
  const t = ps.take(1, p.token)!;
  ps.restore(t);
  assert.equal(ps.get(1), p);
  ps.take(1, p.token);
  c.advance(200_000);
  ps.restore(t);
  assert.equal(ps.get(1), undefined);
});

test('a failing check means no offer', async () => {
  const ps = new PendingSaves();
  const p = ps.add(1, { url: 'u', username: 'a', password: 'b' }, async () => {
    throw new Error('locked');
  });
  assert.equal(await p.check, null);
  ps.clear(1);
});
