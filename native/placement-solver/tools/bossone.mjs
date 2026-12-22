// Standalone runner for the leader / hidden-core fields recorded by `jsref.mjs --boss` (<out>/boss/<seed>.jsonl): rebuilds
// each field as the match runs it with no human authority — createBattleFromSpec(spec, ds, { sharedBoss: CreditPool over
// a SharedBossPool }), the match's enemyLeak / lpLoss hooks on the team LP, the FieldRunner's overtime drain and team-LP
// force end — and checks its per-tick digests (and team LP) against the recorded ones.
//   node tools/bossone.mjs <boss.jsonl> [--line K] [--dump TICK] [--trace T0-T1] --version act3autochess@V3_1
// --dump TICK prints the full unit state at that tick; --trace prints every `damaged` event of ticks T0..T1.
import fs from 'node:fs';
import { fileURLToPath, pathToFileURL } from 'node:url';

const REPO = process.env.SP_REPO || fileURLToPath(new URL('../../third_party/Stronghold-Protocol', import.meta.url));
const R = (p) => pathToFileURL(`${REPO}/${p}`).href;
await import(R('tools/versions/runtime.mjs'));
const { getData } = await import(R('server/data.js'));
const { DataSource } = await import(R('server/sim/simdata.js'));
const { createBattleFromSpec } = await import(R('server/sim/spec.js'));
const { SharedBossPool, CreditPool } = await import(R('server/match/finalAssault.js'));
const { TICK } = await import(R('server/sim/constants.js'));
const DV = new DataView(new ArrayBuffer(8));
const mixF = (h, x) => { DV.setFloat64(0, x, true); for (let i = 0; i < 8; i++) { h ^= DV.getUint8(i); h = Math.imul(h, 16777619) >>> 0; } return h; };
// the state digest of jsref / simone.mjs / the Rust Battle::digest
const digest = (b) => {
  let h = 2166136261;
  h = mixF(h, b.tickCount);
  for (const u of b.units) {
    h = mixF(h, u.id); h = mixF(h, u.alive ? 1 : 0); h = mixF(h, u.deployed ? 1 : 0);
    h = mixF(h, u.x); h = mixF(h, u.y); h = mixF(h, u.hp); h = mixF(h, u.skill ? u.skill.sp : -1); h = mixF(h, u.buffs.length);
  }
  for (const p of b.players) h = mixF(h, p.dp);
  return h;
};

const args = process.argv.slice(2).filter((x, i, a) => x !== '--version' && a[i - 1] !== '--version');
const file = args[0];
const opt = (k) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : null; };
const onlyLine = opt('--line') != null ? +opt('--line') : null;
const dumpTick = opt('--dump') != null ? +opt('--dump') : null;
const [tr0, tr1] = (opt('--trace') || '-1--1').split('-').map(Number);

const data = getData({ log: { warn() {}, error() {}, info() {} } });
const ds = new DataSource(data, null);
const fullState = (b) => b.units.map((u) => [u.id, u.kind, u.defId, u.alive ? 1 : 0, u.deployed ? 1 : 0, u.x, u.y, u.hp, u.skill ? u.skill.sp : null,
  u.buffs.map((f) => [f.key, f.stacks ?? 1, Number.isFinite(f.timeLeft) ? f.timeLeft : null]), u.atkCd ?? null]);

const lines = fs.readFileSync(file, 'utf8').trim().split('\n');
let bad = 0, ok = 0;
lines.forEach((l, k) => {
  if (onlyLine != null && k !== onlyLine) return;
  const rec = JSON.parse(l);
  const pool = new SharedBossPool(rec.pool.maxHp);
  pool.hp = rec.pool.hp;
  const b = createBattleFromSpec(rec.spec, ds, { sharedBoss: new CreditPool(pool), logger: {}, recordEvents: false });
  let team = rec.teamLp;
  const loss = (n) => { n = Number(n); if (team == null || !Number.isFinite(n) || !(n > 0)) return; team = Math.max(0, team - n); };
  b.on('enemyLeak', (c) => { const e = c && c.enemy; if (e) loss(Number.isFinite(e.lpr) && e.lpr >= 0 ? e.lpr : 1); }, { priority: -1000, owner: 'match' });
  b.on('lpLoss', (c) => loss(c && c.amount), { priority: -1000, owner: 'match' });
  b.on('damaged', (c) => {
    if (b.tickCount + 1 < tr0 || b.tickCount + 1 > tr1) return;
    console.log(JSON.stringify(['dmg', b.tickCount + 1, c.source?.id ?? null, c.credit?.id ?? null, c.target?.id, c.amount, c.type, c.dmg?.tags ?? null]));
  }, { priority: -100000, owner: 'trace' });
  const cap = Math.ceil(rec.hardCap / TICK);
  let ticks = 0, steps = 0, applied = 0, first = -1;
  while (ticks < cap) {
    ticks++;
    if (!b.finished) {
      b.step(); steps++;
      if (first < 0 && (digest(b) !== rec.hashes[steps - 1] || team !== rec.lp[steps - 1])) first = steps;
      if (dumpTick === steps) console.log(JSON.stringify(fullState(b)));
    }
    const over = (ticks * TICK) / rec.timeScale - rec.overtimeStartReal;
    const due = over >= 1 ? Math.floor(over) * rec.drainReal : 0;
    if (due > applied) { const d = due - applied; applied = due; loss(d); }
    if (team <= 0 && pool.hp > 0) { b.forceEnd('forced'); break; }
    if (b.finished) break;
  }
  if (!b.finished) b.forceEnd('timeout');
  if (first < 0 && steps !== rec.ticks) first = Math.min(steps, rec.ticks) + 1;
  if (first >= 0) { bad++; console.log(`line ${k} ${rec.kind} r${rec.r}: first difference at tick ${first} (ticks js ${rec.ticks} here ${steps})`); } else ok++;
});
console.log(`${ok} identical, ${bad} different`);
process.exit(bad ? 1 : 0);
