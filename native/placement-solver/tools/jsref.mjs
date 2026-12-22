// JS reference for the Rust port: the policy mode of stronghold-rl/econ/full/env_full.mjs (no teacher, no labelling, no
// diagnostics), single-threaded or in worker threads, plus an optional per-step state trace for differential testing.
// It must reproduce env_full.mjs exactly (tools/check_jsref.mjs compares games.json and the trajectory arrays).
//
//   node jsref.mjs <out_dir> <games> <seed0> <net> [greedy=0] [jobs=1] [--trace] --version act3autochess@V3_1
//
// env (same meaning as env_full.mjs): ECON_PHI, ECON_NOHUNT (default on), ECON_HARDBAN, ECON_SALT, ECON_BANOBS.
// --trace writes <out>/trace/<seed>.jsonl: one line per event:
//   { ev: 'dec', r, step, st: <state>, k: #cands, cands: [[t,A,B,I,Y,dyn…]…], obs: [[i, v]…] (nonzero), a, logp, value, logits }
//   { ev: 'prep', r, st } at every prep start (after the round start / 机变), { ev: 'battle', r, res } per normal battle,
//   { ev: 'score', r, sc } at every prep end, { ev: 'end', … }.
// The trajectory arrays are also written at full float32 precision (obs.f32, cd.f32) next to the f16 ones.
// --teach (env_full's ECON_TEACH=1 path; env ECON_TEACH_PN / _BN / _BB / _S / _LAM / _LOWLP as there): at every prep end the
// stronghold-rl/exp/teacher2.mjs placement search labels the board (sampled normal rounds, every boss round), boss rounds
// are fought for real with the teacher's layout, and the match plays out; writes <out>/pdata.jsonl exactly as env_full.mjs
// and <out>/teach/<seed>.jsonl: every teacher battle — { r, kind, seed, spec (the battle options as JSON), ticks, hashes,
// end, result } (--teach-hashes adds the per-tick digests).
import { Worker, isMainThread, parentPort, workerData } from 'node:worker_threads';
import { fileURLToPath, pathToFileURL } from 'node:url';
import fs from 'node:fs';

const ROOT = fileURLToPath(new URL('../../', import.meta.url));   // the repository root (ends with /)
const REPO = process.env.SP_REPO || `${ROOT}third_party/Stronghold-Protocol`;
const GF = process.env.GF_SIM || `${ROOT}third_party/GarrisonFarm/garrison_sim`;
const ECON = `${ROOT}training/econ/`;
const HERE = `${ECON}full/`;
// the data version (--version, as every tool); the worker threads are started with the same one
const VERSION = (() => { const a = process.argv.slice(2); const i = a.indexOf('--version'); return i >= 0 ? a[i + 1] : 'act3autochess@V3_1'; })();
const MODE = process.env.ECON_MODE || 'mode_single_20';
const BAND = process.env.ECON_BAND || 'band_bonus';
const SCORE = process.env.ECON_SCORE || 'score7.mjs';
const SELF = fileURLToPath(import.meta.url);

async function makeRunner(W) {
  const R = (p) => pathToFileURL(`${REPO}/${p}`).href;
  await import(R('tools/versions/runtime.mjs'));
  const { Match } = await import(R('server/match/Match.js'));
  const { PlayerState } = await import(R('server/match/PlayerState.js'));
  const { checkLoadout } = await import(R('shared/protocol.js'));
  const rules = await import(pathToFileURL(`${ECON}rules.mjs`).href);
  const { VirtualScheduler } = await import(R('server/match/scheduler.js'));
  const { bannedChessForBonds, SharedPool } = await import(R('server/match/pool.js'));
  const { getData } = await import(R('server/data.js'));
  const { runMatch } = await import(R('tools/ai/run-match.mjs'));
  const { defineBotStrategy, LEGACY_BOT } = await import(R('server/match/botStrategyContract.js'));
  const B = await import(R('server/match/bot.js'));
  const X = await import(pathToFileURL(`${GF}/gfexec.mjs`).href);
  const C = await import(pathToFileURL(`${HERE}cands.mjs`).href);
  const { loadPolicy, forwardFast: forward, sample } = await import(pathToFileURL(`${HERE}policy.mjs`).href);
  const { frontOf } = await import(R('server/sim/dir.js'));
  const { rehearsalCap } = await import(R('server/sim/rehearsal.js'));
  const { HARD_CAP_SECONDS } = await import(R('server/match/fields.js'));
  const { scoreLineup } = await import(pathToFileURL(`${ECON}${SCORE}`).href);
  const data = getData({ log: { warn() {}, error() {}, info() {} } });
  const V = C.vocab(data);
  const TEACH = W.teach ? await (await import(pathToFileURL(`${ECON}../exp/teacher2.mjs`).href)).makeTeacher({ REPO, Match, data, W: W.teach }) : null;
  const pol = W.net ? loadPolicy(W.net, V) : null;
  let BANS = null;
  let wrs = 0x9e3779b9;
  rules.install({ Match, PlayerState, garrisons: Array.isArray(data.garrisons) ? data.garrisons : Object.values(data.garrisons || {}), rng: () => ((wrs = (Math.imul(wrs, 1664525) + 1013904223) >>> 0) / 4294967296), forceBondGroup: 0, noBotDiy: true });
  const LOADOUT = (() => { try { return JSON.parse(fs.readFileSync(`${ECON}loadout.json`, 'utf8')); } catch { return {}; } })();
  const enemiesOf = (wave) => (wave?.spawns || []).reduce((s, sp) => s + (sp.count || 1), 0);
  const tryDo = (f) => { try { return C.okR(f()); } catch { return false; } };

  // ---- trace helpers
  let TR = null;            // per-game event list when tracing
  let curM = null;
  const pieceS = (p) => (p ? [p.uid, p.kind, p.id, p.dir ?? null, (p.items || []).map((x) => [x.uid, x.id]), p.poolCopies ?? 0, p.boughtRound ?? null, p.count ?? null, p.ownerUid ?? null, JSON.stringify(p.meta || {})] : null);
  const stateS = (m, ps) => {
    const gd = ps.gd || m.gd;
    const shop = ps.shop;
    return {
      ph: m.phase, f: ps.funds, pf: ps.pendingFunds, lp: ps.lp, cap: ps.deployCap, dc: ps.deployCount,
      shop: [shop.level, shop.upgradePrice, shop.freeRefreshes, !!shop.frozen, shop.refreshPrice ?? null, shop.slots.map((s) => (s ? [s.kind, s.id, s.sold ? 1 : 0, ps.priceOf(s), JSON.stringify(Object.fromEntries(Object.entries(s).filter(([k]) => !['kind', 'id', 'sold'].includes(k))))] : null))],
      board: [...ps.board.entries()].map(([k, p]) => [k, ...pieceS(p)]),
      hand: ps.hand.map(pieceS), temp: ps.temp.map(pieceS),
      bonds: Object.entries(ps.bonds || {}).filter(([, v]) => v && (v.count || v.layers || v.active)).map(([b, v]) => [b, v.count, v.tier, v.layers || 0, !!v.active]),
      layers: Object.entries(ps.layers || {}).filter(([, v]) => v),
      offers: (ps.offers || []).map((o) => [o.tier ?? null, o.source ?? null, (o.slots || []).map((s) => [s.kind, s.id, s.sold ? 1 : 0])]),
      bounties: (ps.bounties || []).map((b) => [b.id, b.roundsLeft, b.card?.effectId ?? b.card?.id ?? null, b._econPick ?? null]),
      eff: (ps.effects || []).map((e) => [e.id, e.key, e.counter ?? null, JSON.stringify(e.data ?? null)]),
      counters: JSON.stringify(ps.counters || {}), round: JSON.stringify(ps.round || {}), stats: JSON.stringify(ps.stats || {}),
      econ: [JSON.stringify(ps._econAcc || {}), ps._econBounty || 0, [...(ps._econLinks || [])]],
      rng: [m.rngSetup.state(), m.rngShop.state(), m.rngWaves.state(), m.rngDraft.state(), m.rngBots.state(), m.rngMeta.state(), wrs],
      uid: m.uidSeq,
      pool: [...m.pool.entries].filter(([, e]) => e.left !== e.cap).map(([id, e]) => [id, e.left]),
      ipool: [...(m.itemPool?.debt || [])],
      cmd: JSON.stringify({ c: ps.command ?? null, m: ps.commandMarks, d: ps.commandDrafts, x: ps.commandDiscounts }),
    };
    void gd;
  };
  const ev = (o) => { if (TR) TR.push(JSON.stringify(o)); };
  // ---- battle reference (--battles N): preview battles of the fielded board at every normal-round prep end
  let BT = null;
  const DV = new DataView(new ArrayBuffer(8));
  /** FNV-1a over the f64 bytes (little endian) of x */
  const mixF = (h, x) => { DV.setFloat64(0, x, true); for (let i = 0; i < 8; i++) { h ^= DV.getUint8(i); h = Math.imul(h, 16777619) >>> 0; } return h; };
  /** per-tick state digest: every unit ever created (id, alive, deployed, x, y, hp, sp, buff count), each player's DP */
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
  function runBattles(m, ps, cap) {
    if (!BT || !m.wave || !ps.board.size) return;
    const opts0 = m._normalOpts(ps, { preview: true });
    const spec = JSON.parse(JSON.stringify(opts0));
    for (let i = 0; i < W.battles; i++) {
      const seed = (((m.seed * 7919) ^ (m.round * 31337) ^ ((i + 1) * 104729)) >>> 0);
      const b = m.newBattle({ ...opts0, seed, fieldId: `r:${ps.playerId}` }, { preview: true });
      const hashes = []; const full = {};
      let t = 0;
      while (t < cap && !b.finished) { b.step(); t++; hashes.push(digest(b)); if (t % 30 === 0) full[t] = fullState(b); }
      if (!b.finished) b.forceEnd('timeout');
      const res = b.result();
      BT.push(JSON.stringify({ r: m.round, i, seed, spec, cap, ticks: t, hashes, full, end: fullState(b), errors: b.errorCount || 0, errs: (b.errors || []).map((e) => `${e.label}|${e.who}|${e.message}`),
        result: res ? { reason: res.reason ?? b.reason ?? null, perPlayer: res.perPlayer } : null }));
    }
  }
  // ---- leader / hidden-core reference (--boss): the LIVE Final Assault / Hidden Core battles of the match (newBattle with
  // kind 'boss' / 'hidden'), their per-tick digests taken around the battle's own step() as the match drives it
  let BB = null;
  if (W.boss && !Match.prototype.__jsrefBoss) {
    // client-combat mode (the env's default): a boss field with no human authority is built by _specBattle from its JSON
    // spec and a CreditPool over the round's SharedBossPool, then stepped by a FieldRunner (onTick: overtime drain, the
    // team-LP force end); digests are taken after each of the battle's own step()s
    const sb = Match.prototype._specBattle;
    Match.prototype.__jsrefBoss = true;
    Match.prototype._specBattle = function (spec, o2 = {}) {
      const b = sb.call(this, spec, o2);
      if (BB && this === curM && spec && (spec.kind === 'boss' || spec.kind === 'hidden')) {
        const pool = this.bossPool;
        const rec = { kind: spec.kind, r: this.round, seed: spec.seed, fieldId: spec.fieldId, spec: JSON.parse(JSON.stringify(spec)),
          pool: pool ? { maxHp: pool.maxHp, hp: pool.hp } : null, teamLp: this.teamLp, overtimeStartReal: this.bossOvertimeStartReal,
          timeScale: this.gd.combatTimeScale, drainReal: this.gd.bossOvertimeDrainReal, hardCap: HARD_CAP_SECONDS,
          hashes: [], lp: [], full: {} };
        BB.push(rec);
        const m = this;
        const step = b.step.bind(b);
        b.step = (...a) => { const r = step(...a); rec.hashes.push(digest(b)); rec.lp.push(m.teamLp); if (rec.hashes.length % 30 === 0) rec.full[rec.hashes.length] = fullState(b); return r; };
        rec.fin = () => { if (rec.end) return; rec.ticks = rec.hashes.length; rec.end = fullState(b); rec.errors = b.errorCount || 0;
          rec.errs = (b.errors || []).map((e) => `${e.label}|${e.who}|${e.message}`); rec.reason = b.reason ?? b.endReason ?? null;
          rec.poolEnd = pool ? pool.hp : null; rec.teamLpEnd = m.teamLp; };
      }
      return b;
    };
  }
  // ---- teacher battles (--teach): every preview battle the teacher builds (evalNormal / evalBoss) while it labels
  let TB = null, inTeach = false;
  if (W.teach && !Match.prototype.__jsrefTeach) {
    Match.prototype.__jsrefTeach = true;
    const nb = Match.prototype.newBattle;
    Match.prototype.newBattle = function (opts, o = {}) {
      const b = nb.call(this, opts, o);
      if (!TB || !inTeach || this !== curM || !o.preview) return b;
      const rec = { r: this.round, kind: opts.kind, seed: opts.seed, fieldId: opts.fieldId ?? null, spec: JSON.parse(JSON.stringify({ ...opts, sharedBoss: opts.sharedBoss ? { maxHp: opts.sharedBoss.maxHp, hp: opts.sharedBoss.hp } : null })), hashes: W.teachHashes ? [] : null };
      TB.push(rec);
      const step = b.step.bind(b);
      let n = 0;
      b.step = (...a) => { const r = step(...a); n++; if (rec.hashes) { rec.hashes.push(digest(b)); if (n % 30 === 0) (rec.full ??= {})[n] = fullState(b); } return r; };
      rec.fin = () => { rec.ticks = n; rec.end = fullState(b); rec.reason = b.reason ?? null; const res = b.result(); rec.result = res ? { perPlayer: res.perPlayer } : null; rec.errors = b.errorCount || 0; };
      return b;
    };
  }
  if (W.trace) {
    const settle = Match.prototype.settle;
    Match.prototype.settle = function (plan, ur) {
      if (TR && this === curM) for (const [pid, r] of this.lastResults) ev({ ev: 'battle', r: this.round, pid, res: r });
      return settle.call(this, plan, ur);
    };
  }

  async function one(t) {
    TR = W.trace ? [] : null;
    BT = W.battles ? [] : null;
    BB = W.boss ? [] : null;
    TB = W.teach ? [] : null;
    const pdata = [], lpTrack = []; let tms = 0;
    let trs = (Math.imul(t.seed ^ 0x5bd1e995, 2654435761)) >>> 0;   // the teacher's own stream (env_full.mjs)
    const trnd = () => ((trs = (Math.imul(trs, 1664525) + 1013904223) >>> 0) / 4294967296);
    wrs = (Math.imul(t.seed ^ 0x27d4eb2f, 2246822519) ^ 0x9e3779b9) >>> 0;
    let rs = ((t.seed * 2654435761) ^ Math.imul(+(process.env.ECON_SALT || 0), 0x9e3779b1)) >>> 0;
    const rnd = () => ((rs = (rs * 1664525 + 1013904223) >>> 0) / 4294967296);
    const traj = [];
    const scores = [];
    let phi = 0, done = false;
    let st = { refreshes: 0, buys: 0, sells: 0, steps: 0 };
    let lastScore = null;
    let obsDim = 0;
    let decN = 0;

    const encode = (m, ps, ctx, phase) => {
      const gd = ps.gd || m.gd;
      const base = X.obsSize(gd), ext = C.extraSize(gd);
      BANS ??= pol ? pol.P['s0.w'].shape[1] === base + ext + C.banSize() : W.banObs;
      obsDim = base + ext + (BANS ? C.banSize() : 0);
      const obs = new Float32Array(obsDim);
      X.encode(m, ps, X.view(m, ps), st, obs.subarray(0, base));
      C.encodeExtra(m, ps, ctx, phase, lastScore, obs, base);
      if (BANS) C.encodeBans(m, ps, gd, obs, base + ext);
      return obs;
    };
    const record = (obs, cands, a, logp, value, round) => { traj.push({ obs, cands: cands.map((c) => ({ t: c.t, A: c.A, B: c.B, I: c.I, Y: c.Y, dyn: c.dyn })), a, logp, value, round, phi }); };
    const trDec = (m, ps, obs, cands, a, logp, value, logits) => {
      if (!TR) return;
      const nz = []; for (let i = 0; i < obs.length; i++) if (obs[i] !== 0) nz.push([i, obs[i]]);
      ev({ ev: 'dec', r: m.round, step: decN++, st: stateS(m, ps), k: cands.length, cands: cands.map((c) => [c.t, c.A, c.B, c.I, c.Y, ...c.dyn, JSON.stringify(c.act)]), obs: nz, a, logp, value, logits: logits ? [...logits] : null });
    };
    const decide = (m, ps, ctx, phase, cands) => {
      const obs = encode(m, ps, ctx, phase);
      if (cands.length === 1) { record(obs, cands, 0, 0, 0, m.round); trDec(m, ps, obs, cands, 0, 0, 0, null); return 0; }
      const { logits, value } = forward(pol, obs, cands);
      const { a, logp } = sample(logits, rnd, !!W.greedy);
      record(obs, cands, a, logp, value, m.round);
      trDec(m, ps, obs, cands, a, logp, value, logits);
      return a;
    };
    function scoreNow(m, ps) {
      return scoreLineup(ps.gd || m.gd, ps, { round: m.round, enemies: enemiesOf(m.wave || m.bossGroupOf?.(ps)?.wave), bossId: m.bossId });
    }
    function finishPrep(m, ps) {
      try {
        const sc = scoreNow(m, ps);
        scores.push({ r: m.round, total: sc.total, dmg: sc.dmg, surv: sc.surv, pen: sc.pen });
        phi = W.PHI * sc.total;
        ev({ ev: 'score', r: m.round, sc: { total: sc.total, dmg: sc.dmg, surv: sc.surv, pen: sc.pen }, per: sc.per.map((p) => [p.id, p.tile, p.dps, p.dmg]), st: stateS(m, ps) });
        // --boss plays on through the Final Assault / Hidden Core (the env itself stops at the last prep)
        if (W.teach ? m.round > (m.gd.hiddenRound || m.gd.bossRound) : (!W.boss && (!m.wave || m.round >= 14))) done = true;
      } catch (e) { scores.push({ r: m.round, err: String(e?.stack || e).slice(0, 300) }); done = true; }
    }
    function* layoutOnly(m, ps) {
      const chosen = C.boardChess(ps).map(([, p]) => p);
      if (!chosen.length) return;
      const plan = yield* B.planLayoutSteps(m, ps, chosen);
      const dirOf = (uid) => (plan && plan.dirs instanceof Map ? plan.dirs.get(uid) : null) ?? 'RIGHT';
      for (const p of [...ps.board.values()]) if (p && p.kind === 'token') { const i = C.freeHandIdx(ps); if (i >= 0) tryDo(() => ps.move(p.uid, { area: 'hand', idx: i })); }
      for (let pass = 0; pass < 3; pass++) {
        let moved = false;
        for (const p of chosen) {
          const k = plan.get(p.uid); if (!k) continue;
          const loc = ps.find(p.uid); if (!loc) continue;
          if (loc.area === 'board' && loc.key === k && (loc.piece.dir || 'RIGHT') === dirOf(p.uid)) continue;
          const [r, c] = k.split(',').map(Number);
          if (tryDo(() => ps.move(p.uid, { area: 'board', row: r, col: c }, dirOf(p.uid))) && loc.key !== k) moved = true;
        }
        if (!moved) break;
      }
      for (const p of chosen) { const loc = ps.find(p.uid); if (loc && loc.area !== 'board' && ps.deployCount < ps.deployCap) C.apply(m, ps, { act: { kind: 'field', uid: p.uid } }); }
      C.autoLinks(m, ps);
      C.placeLinks(m, ps, frontOf);
      ev({ ev: 'layout', r: m.round, plan: [...plan.entries()], dirs: plan.dirs instanceof Map ? [...plan.dirs.entries()] : null, st: stateS(m, ps) });
    }
    const strategy = defineBotStrategy({
      id: 'full', base: LEGACY_BOT,
      pickBand(m, ps) { return m.gd.bandIds().includes(BAND) && !m.bandTaken(BAND, ps.playerId) ? BAND : B.botPickBand(m, ps); },
      pickCard(m, ps, cards, available) {
        const killChance = (k) => { try { return B.bountyKillChance(m, ps, k); } catch { return 0.5; } };
        const ctx = C.context(m, ps);
        const cands = C.enumerate(m, ps, ctx, 'card', { cards, available, killChance });
        if (!pol) return LEGACY_BOT.pickCard(m, ps, cards, available);
        if (!cands.length) return available[0];
        ev({ ev: 'cards', r: m.round, cards: cards.map((k) => JSON.stringify(k)), available: [...available] });
        return cands[decide(m, ps, ctx, 'card', cands)].act.idx;
      },
      *prepBegin(m, ps) {
        m.botRehearsal = 0;
        st = { refreshes: 0, buys: 0, sells: 0, steps: 0 };
        lastScore = (() => { try { return scoreNow(m, ps); } catch { return null; } })();
        if (!ps.alive || ps.ready) return null;
        m.autoPickPersonalChoice?.(ps, 'bot');
        ev({ ev: 'prep', r: m.round, st: stateS(m, ps), wave: m.wave ? JSON.stringify(m.wave) : null, last: lastScore ? [lastScore.total, lastScore.dmg, lastScore.surv, lastScore.pen] : null });
        let steps = 0, fails = 0, froze = false;
        const fieldedNow = new Set(), benchedNow = new Set(), linkedNow = new Set();
        while (steps < 160) {
          const phase = ps.offers?.length ? 'offer' : 'econ';
          const ctx = C.context(m, ps);
          const cands = C.enumerate(m, ps, ctx, phase, { frozeThisPrep: froze, fielded: fieldedNow, benched: benchedNow, linked: linkedNow });
          const k = decide(m, ps, ctx, phase, cands);
          const c = cands[k]; steps++; st.steps++;
          if (c.act.kind === 'end') break;
          const ok = C.apply(m, ps, c);
          if (c.act.kind === 'skipOffer' || (!ok && phase === 'offer')) { ps.offers.shift(); ps.dirty?.(); }
          if (ok) {
            if (c.act.kind === 'freeze') froze = true;
            if (c.act.kind === 'field') fieldedNow.add(c.act.uid);
            if (c.act.kind === 'bench') benchedNow.add(c.act.uid);
            if (c.act.kind === 'link') linkedNow.add(c.act.source);
            if (c.act.kind === 'refresh') st.refreshes++;
            if (c.act.kind === 'buy') st.buys++;
            if (c.act.kind === 'sell') st.sells++;
            if (['field', 'bench', 'sell', 'equip', 'buy', 'offer'].includes(c.act.kind)) lastScore = (() => { try { return scoreNow(m, ps); } catch { return lastScore; } })();
          } else if (++fails > 12) break;
          if (TR) ev({ ev: 'act', r: m.round, ok, kind: c.act.kind });
          if (steps % 6 === 0) yield;
        }
        yield* layoutOnly(m, ps);
        return null;
      },
      *prepEnd(m, ps) {
        if (!ps.alive || ps.ready) return;
        if (W.noHunt) ps._botFaHunt = m.round;
        try { B.resolveTemp(m, ps); } catch { /* none */ }
        if (C.freeHandIdx(ps) < 0) { try { B.freeHandSlot(m, ps); } catch { /* keep */ } }
        if (TEACH) {
          const t0 = performance.now();
          inTeach = true;
          try {
            let lpSet = null;
            if (!m.wave && m.round === m.gd.bossRound && trnd() < (W.teach.bossLowLp ?? 0.5)) { lpSet = 4 + Math.floor(trnd() * 21); ps.lp = Math.min(ps.lp, lpSet); ps.dirty?.(); }
            const { rec, lp, leaks } = TEACH.label(m, ps, trnd);
            if (rec && lpSet != null) rec.lpSet = lpSet;
            if (lp != null) lpTrack.push([m.round, +lp.toFixed(2), +leaks.toFixed(1)]);
            if (rec) { if (rec.boss) rec.applied = TEACH.apply(m, ps, rec.best); pdata.push(rec); }
          } catch (e) { pdata.push({ round: m.round, err: String(e?.stack || e).slice(0, 400) }); }
          inTeach = false;
          tms += performance.now() - t0;
        }
        finishPrep(m, ps);
        if (BT) runBattles(m, ps, rehearsalCap(m.wave && m.wave.timeLimit));
        m.autoPickPersonalChoice?.(ps, 'bot');
        tryDo(() => ps.setReady(true));
      },
    });
    let summary = null;
    const m = new Match({
      roomCode: 'EF', mode: 'solo', difficulty: data.config.modes[MODE].difficulty, modeId: MODE,
      seats: [{ seat: 0, playerId: 'ai_0', name: 'AI', isBot: true, connected: true }],
      seed: t.seed, data, log: { info() {}, debug() {}, warn() {}, error() {} }, scheduler: new VirtualScheduler(), botRehearsal: 0,
      botStrategy: strategy, botStrategySeats: {}, send: () => true, broadcast: () => {}, onEnd: (s) => { summary = s; },
    });
    curM = m;
    // JSREF_FOCUSLOG=1: log every bondPlan recomputation (ps._botFocus written) with its caller chain (trace event 'focus')
    if (TR && process.env.JSREF_FOCUSLOG) {
      const ps0 = m.order[0];
      let fv;
      Object.defineProperty(ps0, '_botFocus', { configurable: true, get: () => fv, set: (v) => {
        fv = v;
        const fr = String(new Error().stack).split('\n').slice(2, 12).map((l) => (l.match(/at (\S+)/) || [])[1]).filter(Boolean);
        ev({ ev: 'focus', r: m.round, ph: m.phase, focus: v?.focus ?? null, second: v?.second ?? null, key: v?.key ?? null, from: fr });
      } });
    }
    let hardBan = false;
    if (W.hardBan > 0 && ((Math.imul(t.seed ^ 0x5bd1e995, 2654435761) >>> 0) / 4294967296) < W.hardBan) {
      const want = ['preciShip', 'arcaneShip']; const drawn = [...m.disabledBonds];
      let h = (Math.imul(t.seed, 0x27d4eb2f) >>> 0);
      for (const b of want) {
        if (drawn.includes(b)) continue;
        const others = drawn.map((x, i) => [x, i]).filter(([x]) => !want.includes(x));
        if (!others.length) { drawn.push(b); continue; }
        drawn[others[h % others.length][1]] = b; h = (Math.imul(h, 1664525) + 1013904223) >>> 0;
      }
      m.disabledBonds = drawn.sort();
      m.bannedChess = bannedChessForBonds(m.gd, m.disabledBonds, m.staticInactiveBonds);
      m.pool = new SharedPool(m.gd, { banned: m.bannedChess });
      hardBan = true;
    }
    ev({ ev: 'setup', stage: m.stageId, factions: m.factions, boss: m.bossId, hidden: m.hiddenBossId, disabled: m.disabledBonds, staticOff: m.staticInactiveBonds, banned: m.bannedChess, choice: m.bondChoice, rng: [m.rngSetup.state(), m.rngShop.state(), m.rngWaves.state(), m.rngDraft.state(), m.rngBots.state(), m.rngMeta.state()] });
    m.start();
    if (Object.keys(LOADOUT).length) {
      const ps = m.order[0]; const res = checkLoadout(LOADOUT, (id) => (ps.gd || m.gd).chess(id));
      if (res && res.ok) ps.loadout = Object.freeze(Object.fromEntries(Object.entries(res.loadout).map(([id, e]) => [id, Object.freeze({ skill: e.skill, module: e.module ?? null })])));
    }
    await runMatch(m, () => done || summary != null, { maxSteps: 5e6 });
    const ps = m.order[0];
    const scoredR = W.teach ? scores.filter((s) => s.r <= (m.gd.bossRound || 14)) : scores;
    const final = scoredR.length ? scoredR[scoredR.length - 1] : { total: 0 };
    const latePen = scores.filter((s) => s.r >= 8 && s.r <= 13).reduce((a, s) => a + (s.pen || 0), 0);
    const res = { seed: t.seed, hardBan, band: ps?.bandId, rounds: m.round, R: (final.total || 0) - latePen, final, latePen, scores, injected: { bounty: ps?._econBounty || 0 }, n: traj.length, err: scores.find((s) => s.err)?.err || null, D: obsDim };
    if (W.teach) {
      res.pdata = pdata.map((s) => ({ ...s, match: { seed: t.seed, R: (final.total || 0) - latePen, rounds: m.round, win: summary ? !!summary.victory : null, hidden: !!m.hiddenReached, hidSum: m.hiddenLayerSum, hiddenCleared: summary ? !!summary.hiddenCleared : null } }));
      res.fin = { win: summary ? !!summary.victory : null, hidden: !!m.hiddenReached, hidSum: m.hiddenLayerSum, hiddenCleared: summary ? !!summary.hiddenCleared : null, round: m.round, lpTrack };
      res.tms = tms;
      for (const r of TB) { if (r.fin) r.fin(); delete r.fin; }
      res.teach = TB.map((r) => JSON.stringify(r));
    }
    ev({ ev: 'end', res });
    if (traj.length && !W.teach) {
      const n = traj.length, D = traj[0].obs.length, K = traj.reduce((s, x) => s + x.cands.length, 0);
      const obs = new Float32Array(n * D), a = new Int16Array(n), logp = new Float32Array(n), value = new Float32Array(n), round = new Int16Array(n), phiA = new Float32Array(n), kc = new Int32Array(n);
      const ct = new Uint8Array(K), cA = new Uint16Array(K), cB = new Uint16Array(K), cI = new Uint16Array(K), cY = new Uint8Array(K), cd = new Float32Array(K * C.DYN);
      let q = 0;
      traj.forEach((s, i) => {
        obs.set(s.obs, i * D); a[i] = s.a; logp[i] = s.logp; value[i] = s.value; round[i] = s.round; phiA[i] = s.phi; kc[i] = s.cands.length;
        for (const c of s.cands) { ct[q] = c.t; cA[q] = c.A; cB[q] = c.B; cI[q] = c.I; cY[q] = c.Y; cd.set(c.dyn, q * C.DYN); q++; }
      });
      res.traj = { n, D, K, obs, a, logp, value, round, phi: phiA, kc, ct, cA, cB, cI, cY, cd };
    }
    m.dispose();
    if (TR) res.trace = TR;
    if (BT) res.battles = BT;
    if (BB) { for (const r of BB) { if (r.fin) r.fin(); delete r.fin; } res.boss = BB.map((r) => JSON.stringify(r)); }
    return res;
  }
  return one;
}

// ---------------------------------------------------------------- driver (env_full.mjs's main thread, same files)
const FILES = { obs: 'obs.f16', a: 'a.i16', logp: 'logp.f32', value: 'value.f32', round: 'round.i16', phi: 'phi.f32', kc: 'kc.i32', ct: 'ct.u8', cA: 'cA.u16', cB: 'cB.u16', cI: 'cI.u16', cY: 'cY.u8', cd: 'cd.f16' };
if (!isMainThread) {
  const one = await makeRunner(workerData.cfg);
  parentPort.on('message', async (t) => {
    try { parentPort.postMessage({ ok: true, res: await one(t) }); } catch (e) { parentPort.postMessage({ ok: false, res: { seed: t.seed, err: String(e?.stack || e).slice(0, 800), R: 0, n: 0 } }); }
  });
  parentPort.postMessage({ ready: true });
} else {
  const args = process.argv.slice(2).filter((x, i, a) => x !== '--version' && a[i - 1] !== '--version');
  const flags = new Set(args.filter((x) => x.startsWith('--')));
  if (args.some((x) => x.startsWith('--battles='))) fs.mkdirSync(`${args.filter((x) => !x.startsWith('--'))[0]}/battles`, { recursive: true });
  const [OUT, G = '8', S0 = '50000000', NET = '', GREEDY = '0', JOBS = '1'] = args.filter((x) => !x.startsWith('--'));
  const E = process.env;
  const cfg = { net: NET || null, greedy: GREEDY === '1', PHI: +(E.ECON_PHI || 0.5), banObs: E.ECON_BANOBS === '1', hardBan: +(E.ECON_HARDBAN || 0), noHunt: E.ECON_NOHUNT !== '0', trace: flags.has('--trace'), boss: flags.has('--boss'), battles: +((args.find((x) => x.startsWith('--battles=')) || '').split('=')[1] || 0),
    teach: flags.has('--teach') ? { PN: +(E.ECON_TEACH_PN || 0.4), BN: +(E.ECON_TEACH_BN || 24), BB: +(E.ECON_TEACH_BB || 60), S: +(E.ECON_TEACH_S || 2), LAM: +(E.ECON_TEACH_LAM || 0.5), bossLowLp: +(E.ECON_TEACH_LOWLP ?? 0.5) } : null, teachHashes: flags.has('--teach-hashes') };
  fs.mkdirSync(OUT, { recursive: true });
  if (cfg.trace) fs.mkdirSync(`${OUT}/trace`, { recursive: true });
  const tasks = Array.from({ length: +G }, (_, i) => ({ seed: +S0 + i }));
  const fd = Object.fromEntries(Object.entries(FILES).map(([k, f]) => [k, fs.openSync(`${OUT}/${f}`, 'w')]));
  const fdx = { obs: fs.openSync(`${OUT}/obs.f32`, 'w'), cd: fs.openSync(`${OUT}/cd.f32`, 'w') };
  const games = []; let N = 0, Kt = 0, D = 0, next = 0, done = 0; const t0 = Date.now();
  const pdataByGame = new Map();
  if (cfg.teach) fs.mkdirSync(`${OUT}/teach`, { recursive: true });
  const onResult = (r) => {
    if (r.pdata) pdataByGame.set(r.seed, r.pdata);
    if (r.teach && r.teach.length) fs.writeFileSync(`${OUT}/teach/${r.seed}.jsonl`, r.teach.join('\n') + '\n');
    const tr = r.traj;
    if (tr && tr.n) {
      D = tr.D;
      for (const k of Object.keys(FILES)) {
        const arr = tr[k];
        if (k === 'obs' || k === 'cd') { fs.writeSync(fd[k], new Uint16Array(new Float16Array(arr).buffer)); fs.writeSync(fdx[k], new Uint8Array(arr.buffer, arr.byteOffset, arr.byteLength)); }
        else fs.writeSync(fd[k], new Uint8Array(arr.buffer, arr.byteOffset, arr.byteLength));
      }
    }
    if (r.trace) fs.writeFileSync(`${OUT}/trace/${r.seed}.jsonl`, r.trace.join('\n') + '\n');
    if (r.battles && r.battles.length) fs.writeFileSync(`${OUT}/battles/${r.seed}.jsonl`, r.battles.join('\n') + '\n');
    if (r.boss && r.boss.length) { fs.mkdirSync(`${OUT}/boss`, { recursive: true }); fs.writeFileSync(`${OUT}/boss/${r.seed}.jsonl`, r.boss.join('\n') + '\n'); }
    games.push({ ...(r.fin ? { fin: r.fin } : {}), seed: r.seed, hardBan: r.hardBan, start: N, kstart: Kt, n: tr ? tr.n : 0, k: tr ? tr.K : 0, R: r.R, final: r.final, latePen: r.latePen, band: r.band, rounds: r.rounds, err: r.err, injected: r.injected,
      scores: r.scores?.map((s) => [s.r, +(s.total ?? 0).toFixed(3), +(s.dmg ?? 0).toFixed(3), +(s.surv ?? 0).toFixed(3), +(s.pen ?? 0).toFixed(2)]) });
    N += tr ? tr.n : 0; Kt += tr ? tr.K : 0; done++;
    if (done % 100 === 0) process.stderr.write(`${done}/${tasks.length} ${((Date.now() - t0) / 1000) | 0}s\n`);
  };
  if (+JOBS <= 1) {
    const one = await makeRunner(cfg);
    for (const t of tasks) { let r; try { r = await one(t); } catch (e) { r = { seed: t.seed, err: String(e?.stack || e).slice(0, 800), R: 0, n: 0 }; } onResult(r); }
  } else {
    await new Promise((resolve) => {
      let alive = Math.min(+JOBS, tasks.length);
      for (let w = 0, n = alive; w < n; w++) {
        const worker = new Worker(SELF, { workerData: { cfg }, argv: ['--version', VERSION] });
        const feed = () => { if (next >= tasks.length) { worker.terminate(); if (--alive === 0) resolve(); return; } worker.postMessage(tasks[next++]); };
        worker.on('message', (msg) => { if (msg.ready) return feed(); onResult(msg.res); feed(); });
        worker.on('error', (e) => { console.error('worker error', e); if (--alive === 0) resolve(); });
      }
    });
  }
  for (const f of [...Object.values(fd), ...Object.values(fdx)]) fs.closeSync(f);
  games.sort((a, b) => a.start - b.start);
  // pdata.jsonl in seed order (env_full writes in completion order; one job = seed order)
  if (cfg.teach) fs.writeFileSync(`${OUT}/pdata.jsonl`, tasks.flatMap((t) => (pdataByGame.get(t.seed) || []).map((s) => JSON.stringify(s) + '\n')).join(''));
  fs.writeFileSync(`${OUT}/games.json`, JSON.stringify({ N, K: Kt, D, DYN: 48, mode: 'policy', games }));
  const ok = games.filter((g) => !g.err);
  const mean = (a) => a.reduce((x, y) => x + y, 0) / Math.max(1, a.length);
  const Rs = ok.map((g) => g.R).sort((a, b) => a - b);
  console.log(JSON.stringify({ out: OUT, mode: 'policy', games: games.length, errors: games.length - ok.length, N, K: Kt, D, R: +mean(Rs).toFixed(3), median: Rs.length ? +Rs[Rs.length >> 1].toFixed(3) : 0,
    dmg: +mean(ok.map((g) => g.final?.dmg || 0)).toFixed(3), surv: +mean(ok.map((g) => g.final?.surv || 0)).toFixed(3), sec: Math.round((Date.now() - t0) / 1000) }));
}
