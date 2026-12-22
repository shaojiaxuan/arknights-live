// JS reference for synthetic battles (sim_cov --emit): runs each record's spec the way simone.mjs builds a rehearsal
// (new Battle({ preview options, ...spec, seed, fieldId: 'r:ai_0' })) and writes sim_check battle records
// { r, i, name, seed, spec, cap, ticks, hashes, full (every 30 ticks), end, errors }.
//   node tools/synth_ref.mjs <in.jsonl> <out.jsonl> [--from K --to K] --version act3autochess@V3_1
import fs from 'node:fs';
import { fileURLToPath, pathToFileURL } from 'node:url';
const REPO = process.env.SP_REPO || fileURLToPath(new URL('../../third_party/Stronghold-Protocol', import.meta.url));
const R = (p) => pathToFileURL(`${REPO}/${p}`).href;
await import(R('tools/versions/runtime.mjs'));
const { getData } = await import(R('server/data.js'));
const { DataSource } = await import(R('server/sim/simdata.js'));
const { Battle } = await import(R('server/sim/Battle.js'));
const args = process.argv.slice(2).filter((x, i, a) => x !== '--version' && a[i - 1] !== '--version');
const opt = (k) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : null; };
const [inp, outp] = args;
const from = opt('--from') != null ? +opt('--from') : 0, to = opt('--to') != null ? +opt('--to') : Infinity;
const data = getData({ log: { warn() {}, error() {}, info() {} } });
const ds = new DataSource(data, null);
const DV = new DataView(new ArrayBuffer(8));
const mixF = (h, x) => { DV.setFloat64(0, x, true); for (let i = 0; i < 8; i++) { h ^= DV.getUint8(i); h = Math.imul(h, 16777619) >>> 0; } return h; };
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
const fullState = (b) => b.units.map((u) => [u.id, u.kind, u.defId, u.alive ? 1 : 0, u.deployed ? 1 : 0, u.x, u.y, u.hp, u.skill ? u.skill.sp : null,
  u.buffs.map((f) => [f.key, f.stacks ?? 1, Number.isFinite(f.timeLeft) ? f.timeLeft : null])]);
const out = fs.openSync(outp, 'w');
const lines = fs.readFileSync(inp, 'utf8').trim().split('\n');
lines.forEach((l, k) => {
  if (k < from || k >= to) return;
  const rec = JSON.parse(l);
  let b;
  try { b = new Battle({ resourceNumbers: false, data: ds, content: 'full', logger: {}, quiet: true, ...rec.spec, seed: rec.seed, fieldId: rec.fieldId || 'r:ai_0' }); }
  catch (e) { fs.writeSync(out, JSON.stringify({ ...rec, i: k, ticks: 0, hashes: [], full: {}, end: [], errors: 1, buildError: String(e) }) + '\n'); return; }
  const hashes = [], full = {};
  let t = 0;
  while (t < rec.cap && !b.finished) { b.step(); t++; hashes.push(digest(b)); if (t % 30 === 0) full[t] = fullState(b); }
  fs.writeSync(out, JSON.stringify({ ...rec, i: k, ticks: t, hashes, full, end: fullState(b), errors: b.errorCount || 0,
    errs: (b.errors || []).slice(0, 3).map((e) => `${e.label}|${e.who}|${e.message}`) }) + '\n');
});
fs.closeSync(out);
