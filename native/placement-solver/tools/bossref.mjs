// bossref.mjs (2026-12-18): the JS reference of boss rehearsals for sim_check — records the per-tick digests of each input
// record's spec run as teachboss.mjs runs it (a fresh SharedBossPool(spec.boss.poolHp), layer gains on, fieldId rb:ai_0):
//   node tools/bossref.mjs <in.jsonl of {r, name, seed, spec}> <out.jsonl> --version act3autochess@V3_1_1   → {r, kind: 'boss', seed, spec, ticks, hashes}
// (in: e.g. the fieldId b1 records of SH_DUMP_BATTLES). Below: teachboss.mjs's header.
// Re-runs a teacher2 boss rehearsal record (teach2battles.py output, kind boss/hidden) as exp/teacher2.mjs evalBoss does —
// Match.newBattle preview options, a fresh SharedBossPool(spec.boss.poolHp), patches.mjs bossLayers (layer gains on) —
// and checks the per-tick digests; --dump T prints the full state at tick T, --trace a-b the damage / death events.
//   node tools/teachboss.mjs <battles.jsonl> [--line K] [--dump T] [--trace a-b] --version act3autochess@V3_1
import fs from 'node:fs';
import { fileURLToPath, pathToFileURL } from 'node:url';
const REPO = process.env.SP_REPO || fileURLToPath(new URL('../../third_party/Stronghold-Protocol', import.meta.url));
const R = (p) => pathToFileURL(`${REPO}/${p}`).href;
await import(R('tools/versions/runtime.mjs'));
const { getData } = await import(R('server/data.js'));
const { DataSource } = await import(R('server/sim/simdata.js'));
const { Battle } = await import(R('server/sim/Battle.js'));
const { SharedBossPool } = await import(R('server/match/finalAssault.js'));
const args = process.argv.slice(2).filter((x, i, a) => x !== '--version' && a[i - 1] !== '--version');
const opt = (k) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : null; };
const dumpTick = opt('--dump') != null ? +opt('--dump') : null;
const trace = opt('--trace') ? opt('--trace').split('-').map(Number) : null;
const onlyLine = opt('--line') != null ? +opt('--line') : null;
const ds = new DataSource(getData({ log: { warn() {}, error() {}, info() {} } }), null);
const DV = new DataView(new ArrayBuffer(8));
const mixF = (h, x) => { DV.setFloat64(0, x, true); for (let i = 0; i < 8; i++) { h ^= DV.getUint8(i); h = Math.imul(h, 16777619) >>> 0; } return h; };
const digest = (b) => { let h = 2166136261; h = mixF(h, b.tickCount); for (const u of b.units) { h = mixF(h, u.id); h = mixF(h, u.alive ? 1 : 0); h = mixF(h, u.deployed ? 1 : 0); h = mixF(h, u.x); h = mixF(h, u.y); h = mixF(h, u.hp); h = mixF(h, u.skill ? u.skill.sp : -1); h = mixF(h, u.buffs.length); } for (const p of b.players) h = mixF(h, p.dp); return h; };
const fullState = (b) => b.units.map((u) => [u.id, u.kind, u.defId, u.alive ? 1 : 0, u.deployed ? 1 : 0, u.x, u.y, u.hp, u.skill ? u.skill.sp : null, u.buffs.map((f) => [f.key, f.stacks ?? 1, Number.isFinite(f.timeLeft) ? f.timeLeft : null])]);
const out = fs.openSync(args[1], 'w');
const CAP = 27000;
fs.readFileSync(args[0], 'utf8').trim().split('\n').forEach((l, k) => {
  const rec = JSON.parse(l);
  const spec = { ...rec.spec, fieldId: 'rb:ai_0', flags: { ...(rec.spec.flags || {}), layerGainsEnabled: true } };
  const pool = new SharedBossPool(spec.boss.poolHp);
  const b = new Battle({ resourceNumbers: false, data: ds, content: 'full', logger: {}, quiet: true, ...spec, seed: rec.seed, sharedBoss: pool });
  const hashes = []; let t = 0;
  while (t < CAP && !b.finished && pool.hp > 0) { b.step(); t++; hashes.push(digest(b)); }
  fs.writeSync(out, JSON.stringify({ r: rec.r, i: k, name: rec.name, kind: 'boss', seed: rec.seed, spec: { ...spec, seed: rec.seed }, ticks: t, hashes, poolLeft: pool.hp, errors: b.errorCount || 0 }) + '\n');
});
fs.closeSync(out);
