import assert from 'node:assert/strict';
import fs from 'node:fs';
import { auditEnemies } from './diagnose-sim.mjs';
import { REGULATION_KITS } from '../vendor/stronghold-sim/server/sim/content/enemies/regulation.js';

const child = 'enemy_1434_dsshel';
const registries = { KITS: {}, REGULATION_KITS, BOSS_KITS: {}, REGULATION_BOSS_KITS: {}, STATS_ONLY: {} };
const implemented = ['10077_mpbarr','1213_mtrsnp','1216_cansld','2135_shkrbt','10003_trwlpl_2']
  .map(id => 'enemy_' + id);
const other = ['enemy_10123_uareap', 'enemy_99999_audit_mock'];
for (const version of ['v3_1', 'v3_1_1']) {
  const file = new URL('../vendor/stronghold-sim/data/versions/act3autochess-' + version + '/enemies.json', import.meta.url);
  const enemies = JSON.parse(fs.readFileSync(file, 'utf8'));
  const audit = (keys, count, overrides) => auditEnemies(keys.map(enemyKey => ({ enemyKey })),
    new Map(count == null ? [] : [[child, count]]), { enemies: { ...enemies, ...overrides } }, registries).missingKit;
  const find = (...args) => audit(...args).find(m => m.key === child);
  const direct = find([child]);
  assert.equal(direct.derived, false);
  for (const parent of ['enemy_1437_dsfull','enemy_1437_dsfull_2']) {
    const rec = enemies[parent];
    const { bb: t, bbStr: tS } = rec.talents;
    const p1 = t['0.prob1'], p2 = t['0.prob2'];
    assert.equal(p1, version === 'v3_1' ? 0.2 : 0);
    assert.equal(!!find([parent], 0), p1 > 0);
    assert.deepEqual(find([parent, child]), direct);
    assert.equal(find([parent], 2).count, 2);
    assert.equal(find([], 1).derived, true);
    assert.ok(find([parent, 'other'], 0, { other: { summons: [child] } }));
    for (const prob of [undefined, null, false, '', 0.01]) {
      assert.ok(find([parent], 0, { [parent]: { ...rec, talents: { bbStr:tS, bb:{ '0.prob1':prob } } } }));
    }
    assert.ok(find([parent], 0, { [parent]: { ...rec, effectRef:'other' } }));
    for (const key of ['0.enemy_2','0.enemy_3']) {
      assert.ok(find([parent], 0, { [parent]: { ...rec, talents: { bb:t, bbStr:{...tS,[key]:child} } } }));
    }
    assert.ok(find([parent], 0, { [parent]: { ...rec, talents: { bb:t, bbStr:{ '0.enemy_1':child } } } }));
    assert.deepEqual(audit(implemented).filter(m => implemented.includes(m.key)), []);
    const otherFindings = keys => audit(keys).filter(m => other.includes(m.key));
    assert.deepEqual(otherFindings(other).map(m => m.key), other);
    assert.deepEqual(otherFindings([parent, ...other]), otherFindings(other));
    // 直接执行随包母体钩子，验证严格小于的分档及非击杀路径。
    const [kit] = REGULATION_KITS[parent]({t,tS});
    for (const r of [0, 0.2, p1+p2]) {
      for (const reason of ['killed','leaked']) {
        const generated = [];
        kit.death(
          { reason },
          { rng: () => r, spawnEnemy: key => { generated.push(key); return {}; }, addBuff() {}, fx() {} },
          { x: 0, y: 0 },
          {},
        );
        const choice = r < p1 ? 1 : r < p1 + p2 ? 2 : 3;
        assert.deepEqual(generated, reason === 'killed' ? [tS['0.enemy_' + choice]] : []);
      }
    }
  }
}
console.log('PASS enemy audit: both parents and versions, direct and observed spawns, RNG boundaries, other fingerprints');
