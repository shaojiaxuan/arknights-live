/** 仅取开战首帧及此前输入，不读取战后击杀、伤害或换入实绩。 */
import assert from 'node:assert/strict';
import path from 'node:path';
import { createRequire } from 'node:module';
import { createSpecBuilder, loadSimModules, versionToSpId } from './sim-spec-builder.mjs';

const require = createRequire(import.meta.url);
const { ROOT_DIR, tryResolvePrivateRecord, skipPrivate } = require('./record-helper.js');
const { loadChessData } = require('../dist/engine/chess.js');
const { LiveEngine } = require('../dist/engine/engine.js');
const { parseGamePhase } = require('../dist/engine/parsers.js');
const { readRecord } = require('../dist/engine/record.js');
const { resolveChessData } = require('../dist/engine/version.js');

async function checkRecord(file) {
  const rec = readRecord(file);
  const engine = new LiveEngine(resolveChessData(loadChessData(ROOT_DIR), rec), rec.header.seat, true);
  const mods = await loadSimModules(path.join(ROOT_DIR, 'vendor', 'stronghold-sim'));
  const builder = createSpecBuilder(mods);
  const spVersion = versionToSpId(rec.header.gameVersion);
  const raw = mods.getVersionData(spVersion);
  const context = { spVersion, raw, ds: new mods.DataSource(raw, null), gds: new Map() };
  const pending = new Set([8, 9, 11, 12, 13]);
  const preConfirm = [];
  for (const frame of rec.frames) {
    engine.push(frame);
    if (frame.dir === 'c2s' && frame.msg === 376 && [8,11,12].includes(engine.current.round)) {
      const request = engine.buildSimSnapshot();
      const use = request.cmdUses.find(u => u.id === 'aceffect_band_91');
      assert.ok(use && !use.confirmed);
      assert.equal(request.phase, request.round === 8 ? 'battle' : 'prep');
      const player = builder.buildSpecFromSnapshot(request, context).spec.players[0];
      assert.ok(!('commandMarks' in player) && !('commandReserves' in player));
      preConfirm.push(request.round);
    }
    if (frame.dir !== 's2c' || frame.msg !== 302) continue;
    const phase = parseGamePhase(frame.data);
    if (phase?.phase !== 'battle' || !pending.delete(phase.round)) continue;
    const round = phase.round;
    const snapshot = engine.buildSimSnapshot();
    assert.ok(snapshot?.isSelf && snapshot.seat === 1 && snapshot.round === round);
    const confirmed = snapshot.cmdUses.filter(use => use.id === 'aceffect_band_91' && use.confirmed === true);
    if (round === 8) {
      assert.equal(confirmed.length, 0);
    } else {
      assert.equal(confirmed.length, 1);
      const target = confirmed[0].targetEntityId;
      if (round === 9) assert.ok(snapshot.bench.some(unit => unit.uid === target));
      if (round === 11 || round === 12) {
        assert.equal(target, 320);
        assert.equal(snapshot.bench.find(unit => unit.uid === 447)?.handSlot, 0);
      }
    }

    for (const bench of [snapshot.bench, [...snapshot.bench].reverse()]) {
      const built = builder.buildSpecFromSnapshot({ ...snapshot, bench }, context);
      const player = built.spec.players[0];
      const first = built.reserveCandidates?.[0];
      if (round <= 9) {
        assert.equal(first, undefined);
        assert.ok(!Object.hasOwn(player, 'commandReserves'));
      } else if (round === 13) {
        // 槽 0 是装备。首个干员仅作为候选，不能断言其满足受击时的换入条件。
        assert.equal(first?.uid, 190);
        assert.ok(first.slot > 0);
        assert.ok(!Object.hasOwn(player, 'commandReserves'));
      } else {
        assert.deepEqual(first, { uid: 447, slot: 0, commandReserveFor: 320 });
        assert.equal(player.commandReserves?.length, 1);
        const reserve = player.commandReserves[0];
        assert.equal(reserve.uid, 447);
        assert.equal(reserve.kind, 'chess');
        assert.equal(reserve.chessId, 'chess_char_3_11_a');
        assert.equal(reserve.skillIndex, 1);
        assert.equal(reserve.commandReserveFor, 320);
        assert.deepEqual([reserve.row, reserve.col, reserve.dir], [12, 7, 'DOWN']);
        assert.ok(!player.units.some(unit => unit.uid === reserve.uid));
        assert.equal(player.bench.filter(unit => unit.uid === reserve.uid).length, 1);
      }
    }
    if (!pending.size) break;
  }
  assert.deepEqual(preConfirm, [8,11,12]);
  assert.deepEqual([...pending], [], '未找到预期回合的开战快照');
  console.log('PASS 消解空间真实开战输入 R8/9/11/12/13，含反向手牌顺序及诊断候选');
}

const file = tryResolvePrivateRecord('2026-12-19_21-56-38');
if (file) await checkRecord(file);
else skipPrivate('消解空间开战输入');
