// Standalone battle runner for the phase-4 differential tests: rebuilds each battle recorded by
// `jsref.mjs --battles=N` (<out>/battles/<seed>.jsonl) outside the Match — new Battle({ preview options of Match.newBattle,
// ...spec, seed, fieldId }) on the same DataSource — and checks its per-tick digests against the recorded ones.
//   node tools/simone.mjs <battles.jsonl> [--line K] [--dump TICK] [--cov] --version act3autochess@V3_1
// --dump TICK prints the full unit state at that tick; exit 1 on any digest difference.
import fs from 'node:fs';
import { fileURLToPath, pathToFileURL } from 'node:url';

const REPO = process.env.SP_REPO || fileURLToPath(new URL('../../third_party/Stronghold-Protocol', import.meta.url));
const R = (p) => pathToFileURL(`${REPO}/${p}`).href;
await import(R('tools/versions/runtime.mjs'));
const { getData } = await import(R('server/data.js'));
const { DataSource } = await import(R('server/sim/simdata.js'));
const { Battle } = await import(R('server/sim/Battle.js'));

const args = process.argv.slice(2).filter((x, i, a) => x !== '--version' && a[i - 1] !== '--version');
const file = args[0];
const opt = (k) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : null; };
const onlyLine = opt('--line') != null ? +opt('--line') : null;
const dumpTick = opt('--dump') != null ? +opt('--dump') : null;
const trace = opt('--trace') ? opt('--trace').split('-').map(Number) : null;

const data = getData({ log: { warn() {}, error() {}, info() {} } });
const ds = new DataSource(data, null);
const DV = new DataView(new ArrayBuffer(8));
const mixF = (h, x) => { DV.setFloat64(0, x, true); for (let i = 0; i < 8; i++) { h ^= DV.getUint8(i); h = Math.imul(h, 16777619) >>> 0; } return h; };
export const digest = (b) => {
  let h = 2166136261;
  h = mixF(h, b.tickCount);
  for (const u of b.units) {
    h = mixF(h, u.id); h = mixF(h, u.alive ? 1 : 0); h = mixF(h, u.deployed ? 1 : 0);
    h = mixF(h, u.x); h = mixF(h, u.y); h = mixF(h, u.hp); h = mixF(h, u.skill ? u.skill.sp : -1); h = mixF(h, u.buffs.length);
  }
  for (const p of b.players) h = mixF(h, p.dp);
  return h;
};
const fullState = (b) => b.units.map((u) => [u.id, u.kind, u.defId, u.alive ? 1 : 0, u.deployed ? 1 : 0, u.x, u.y, u.hp, u.skill ? u.skill.sp : null,
  u.buffs.map((f) => [f.key, f.stacks ?? 1, Number.isFinite(f.timeLeft) ? f.timeLeft : null])].concat(process.env.XDUMP
    ? [u.atkCd ?? null, u.swing && typeof u.swing === 'object' ? u.swing.at : null, u.skill ? !!u.skill.active : null, u.skill && u.skill.cast ? u.skill.cast.until : null, u.skill ? u.skill.charges : null] : []));

export function build(rec) {
  return new Battle({ resourceNumbers: false, data: ds, content: 'full', logger: {}, quiet: true, ...rec.spec, seed: rec.seed, fieldId: 'r:ai_0' });
}

const lines = fs.readFileSync(file, 'utf8').trim().split('\n');
let bad = 0, ok = 0;
lines.forEach((l, k) => {
  if (onlyLine != null && k !== onlyLine) return;
  const rec = JSON.parse(l);
  const b = build(rec);
  if (trace) b.on('death', (c) => { const t = b.tickCount + 1; if (t < trace[0] || t > trace[1]) return; console.log(JSON.stringify(['death', t, c.unit?.id ?? null, c.reason ?? null, c.killer?.id ?? null, c.unit?.defId])); }, { priority: -100000 });
  if (trace) b.on('damaged', (c) => { const t = b.tickCount + 1; if (t < trace[0] || t > trace[1]) return; console.log(JSON.stringify(['dmg', t, c.source?.id ?? null, c.credit?.id ?? null, c.target?.id ?? null, c.amount, c.type ?? null, c.dmg?.tags ?? null])); }, { priority: -100000 });
  let t = 0, first = -1;
  while (t < rec.cap && !b.finished) {
    b.step(); t++;
    if (first < 0 && digest(b) !== rec.hashes[t - 1]) first = t;
    if (dumpTick === t) console.log(JSON.stringify(fullState(b)));
    if (process.env.UDUMP && t >= +process.env.UDUMP.split(':')[1] && t <= +process.env.UDUMP.split(':')[2]) {
      const u = b.units.find((x) => x.id === +process.env.UDUMP.split(':')[0]);
      if (u) console.error('U', t, u.hp, u.s.maxHp, u.base?.maxHp, JSON.stringify(u.buffs.map((f) => [f.key, f.mods ?? null])));
    }
  }
  if (t !== rec.ticks && first < 0) first = Math.min(t, rec.ticks) + 1;
  if (first >= 0) { bad++; console.log(`line ${k} r${rec.r}: first difference at tick ${first} (ticks js ${rec.ticks} here ${t})`); } else ok++;
});
console.log(`${ok} identical, ${bad} different`);
process.exit(bad ? 1 : 0);
