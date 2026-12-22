// The battle sim's normalised defs, computed by the remake's own DataSource (server/sim/simdata.js) for the bot seat
// of stronghold-rl/econ/loadout.json (the env's only seat): every chess with its loadout (skill / module; potential 6),
// every token variant an owner chess can bring, every enemy, every stage, the 练度 multipliers. The Rust sim reads
// this instead of re-implementing shared/loadoutRecord.js / potential.js / standIn.js / diy.js. Re-run whenever the
// data, the loadout or the remake changes:
//   node tools/gen_simdata.mjs simdata.json --version act3autochess@V3_1 [--diy picks.json|all]
// Also the 补位 def of every chess with a stand-in (`standIns`: getStandIn) and the 自选 defs of the picks asked for
// (`diy` / `diyTokens`, keyed as the DataSource caches getDiy / getDiyToken; `--diy picks.json` = [{ chessId, charId,
// skillIndex, uniEquipId, potential }], `--diy all` = every legal pick of every slot record, no module, potential 6 —
// large; `--diy diy_<tag>.json` = the 选择自编 table of tools/gen_diy.mjs: every candidate (its checked pick, with its
// module) in every slot it can take (the tier's first bringLimits slots), both forms, potential 6 — what ECON_DIY=1 can
// field). The env's bot seat fields no stand-in; battle inputs with `standIn` / `diy` (sim_check on such specs) need them.
import fs from 'node:fs';
import crypto from 'node:crypto';
import { fileURLToPath, pathToFileURL } from 'node:url';

const ROOT = fileURLToPath(new URL('../../', import.meta.url));   // the repository root (ends with /)
const REPO = process.env.SP_REPO || `${ROOT}third_party/Stronghold-Protocol`;
const ECON = `${ROOT}training/econ/`;
const R = (p) => pathToFileURL(`${REPO}/${p}`).href;
await import(R('tools/versions/runtime.mjs'));
const { Match } = await import(R('server/match/Match.js'));
const { VirtualScheduler } = await import(R('server/match/scheduler.js'));
const { checkLoadout } = await import(R('shared/protocol.js'));
const { getData } = await import(R('server/data.js'));
const { DataSource, normalizeStage } = await import(R('server/sim/simdata.js'));
const { officialKitKey, skillSpecSource } = await import(R('server/sim/content/index.js'));
const { traitAttackSpeedRule } = await import(R('server/sim/content/traitMods.js'));
const data = getData({ log: { warn() {}, error() {}, info() {} } });
const OPTS = new Set(['--version', '--diy', '--potential', '--mode']);
const argv = process.argv.slice(2);
const out = argv.filter((x, i, a) => !OPTS.has(x) && !OPTS.has(a[i - 1]))[0] || 'simdata.json';
const diyArg = argv.includes('--diy') ? argv[argv.indexOf('--diy') + 1] : null;
// --potential P (1–6; stronghold-rl env_full ECON_POTENTIAL, d446d2d): the seat owns every operator (the season's chess and
// the 自选 pool) at 潜能 P through the per-player ps.ops — the chess / summon / 自选 defs and `cultivation` at P, 练度 at its
// default; the file records `potential` (sh_env checks it against ECON_POTENTIAL). Absent: 潜能 6, the output as before.
const potArg = argv.includes('--potential') ? argv[argv.indexOf('--potential') + 1] : null;
if (potArg != null && !/^[1-6]$/.test(potArg)) { console.error(`--potential ${potArg}: 1–6`); process.exit(2); }
const POT = potArg != null ? +potArg : null;
// the version's loadout (stronghold-rl econ/version.mjs econPath: econ/loadout.json, or econ/versions/<tag>/ under ECON_VERSION)
const { econPath } = await import(pathToFileURL(`${ECON}version.mjs`).href);
const loadoutText = fs.readFileSync(econPath('loadout.json'), 'utf8');
const LOADOUT = JSON.parse(loadoutText);

// --mode <modeId> (default mode_single_20): the match the defs and bossRules come from; a mode_multi_* id builds a 4-seat
// co-op match of bots ai_0..ai_3 (联合模拟: the boss pool per player count, the co-op hidden-core gate, the mode's tables)
const MODE = argv.includes('--mode') ? argv[argv.indexOf('--mode') + 1] : 'mode_single_20';
const COOP = MODE.startsWith('mode_multi_');
const SEATS = COOP ? [0, 1, 2, 3].map((i) => ({ seat: i, playerId: `ai_${i}`, name: `AI${i}`, isBot: true, connected: true })) : [{ seat: 0, playerId: 'ai_0', name: 'AI', isBot: true, connected: true }];
const m = new Match({ roomCode: 'EF', mode: COOP ? 'coop' : 'solo', difficulty: 'ABYSS', modeId: MODE, seats: SEATS,
  seed: 1, data, log: { info() {}, debug() {}, warn() {}, error() {} }, scheduler: new VirtualScheduler(), botRehearsal: 0, send: () => true, broadcast: () => {}, onEnd: () => {} });
const ps = m.order[0];
const res = checkLoadout(LOADOUT, (id) => (ps.gd || m.gd).chess(id));
if (res && res.ok) ps.loadout = Object.freeze(Object.fromEntries(Object.entries(res.loadout).map(([id, e]) => [id, Object.freeze({ skill: e.skill, module: e.module ?? null })])));
if (POT != null) {
  // env_full.mjs ECON_POTENTIAL: { charId: { potential: P } } for every charId of data.chess and the 自选 owned pool
  const ids = new Set();
  for (const r of Object.values(data.chess || {})) if (r && typeof r.charId === 'string') ids.add(r.charId);
  for (const c of (data.backups?.diy?.ownedPool || [])) if (typeof c === 'string') ids.add(c);
  ps.ops = Object.freeze(Object.fromEntries([...ids].sort().map((c) => [c, Object.freeze({ potential: POT })])));
}
const gd = ps.gd || m.gd;
const ds = new DataSource(data, null);

// JSON of a def: Sets → arrays (sorted as inserted), functions dropped
const withKit = (d) => { const r = traitAttackSpeedRule(d); let src = null; try { src = skillSpecSource(d); } catch { src = 'error'; } return { ...plain(d), kitKey: officialKitKey(d) ?? null, skillSource: src, traitAspd: r ? { value: r.value, clause: r.clause, reason: r.reason, active: !!r.condition } : null }; };
const plain = (v) => JSON.parse(JSON.stringify(v, (k, x) => (x instanceof Set ? [...x] : x instanceof Map ? Object.fromEntries(x) : typeof x === 'function' ? undefined : x)));
const loKey = (lo) => `${lo.skillIndex ?? ''}|${lo.moduleId ?? ''}`;

const chess = {};
const loadouts = {};
// the bot seat's potential / 练度 per chess (PlayerState.cultivationFor: battleInput's `potential` / `cultivate`; null = none)
const cultivation = {};
for (const id of Object.keys(data.chess)) {
  const rec = gd.chess(id);
  if (!rec) continue;
  const lo = ps.loadoutFor(rec);
  // the def at the seat's potential of the chess (cultivationFor; none → the data's own, 6)
  const cv = ps.cultivationFor(rec);
  const inp = { skillIndex: lo.skillIndex ?? null, moduleId: lo.moduleId ?? null, potential: cv ? cv.potential : 6 };
  const d = ds.getChess(id, inp);
  if (!d) continue;
  loadouts[id] = loKey(inp);
  cultivation[id] = cv ? [cv.potential, cv.cultivate] : null;
  chess[`${id}|${loKey(inp)}`] = withKit(d);
  // the default loadout too (kits / content may look a chess up without one)
  const d0 = ds.getChess(id, null);
  if (d0) chess[`${id}|default`] = withKit(d0);
}
const tokens = {};
for (const [tid, t] of Object.entries(data.tokens || {})) {
  const d0 = ds.getToken(tid, null);
  if (d0) tokens[`${tid}||`] = plain(d0);
  for (const id of Object.keys(data.chess)) {
    const od = chess[`${id}|${loadouts[id]}`];
    if (!od) continue;
    const owns = (t.variants && (t.variants[id] || t.variants[String(id).replace(/_b$/, '_a')])) || (od.tokens || []).some((x) => (x?.tokenId ?? x?.id ?? x) === tid);
    if (!owns) continue;
    const d = ds.getToken(tid, id, ds.getChess(id, { skillIndex: od.loadout?.skillIndex ?? null, moduleId: od.loadout?.moduleId ?? null, potential: cultivation[id]?.[0] ?? 6 }).loadout);
    if (d) tokens[`${tid}|${id}|${loadouts[id]}`] = plain(d);
  }
}
const EN = await import(R('server/sim/content/enemies.js'));
const EREG = await import(R('server/sim/content/enemies/regulation.js'));
const BOSSES = await import(R('server/sim/content/bosses.js')).catch(() => ({}));
const REG_BOSSES = await import(R('server/sim/content/regulation-bosses.js')).catch(() => ({}));
const enemies = {};
for (const key of Object.keys(data.enemies || {})) {
  const d = ds.getEnemy(key);
  if (!d) continue;
  const k = d.raw?.effectRef ?? d.key;
  enemies[key] = { ...plain(d), hasKit: !!(EN.KITS[k] || EREG.REGULATION_KITS[k]), statsOnly: !!EN.STATS_ONLY?.[k] };
}
const stages = {};
for (const [sid, s] of Object.entries(data.stages || {})) { const d = normalizeStage(sid, s); if (d) stages[sid] = plain(d); }
const cultivate = {};
for (const c of [0, 1, 2, 3]) cultivate[c] = ds.cultivateMul(c);
const sha = crypto.createHash('sha256').update(loadoutText).digest('hex');
for (const key of Object.keys(enemies)) enemies[key].hasBossKit = !!(BOSSES.BOSS_KITS?.[key] || REG_BOSSES.REGULATION_BOSS_KITS?.[key]);
// the content layer's gameData() records (bonds, items, garrisons, bands, effects)
const game = { bonds: data.bonds, items: data.items, garrisons: data.garrisons, bands: data.bands, effects: data.effects };
// 莱塔尼亚 notes / chorus (bonds/regulation.js installLethania): the allied tokens spawnToken builds from the enemy records
// (normalizeToken(id, lethaniaSummon(id, raw).def)) and their base-stat overrides
const { lethaniaSummon } = await import(R('server/sim/content/bonds/lethania.js'));
const { normalizeToken } = await import(R('server/sim/simdata.js'));
game.lethaniaTokens = {};
for (const id of ['enemy_9025_aclts', 'enemy_9026_acltm']) {
  const raw = ds.getEnemy(id)?.raw;
  if (!raw) continue;
  const s = lethaniaSummon(id, raw);
  const ranged = s.kit.trait.attack === 'ranged';
  game.lethaniaTokens[id] = { def: plain(normalizeToken(id, s.def)), stats: s.stats, ranged, radius: s.kit.trait.attackRangeRadius, raw: plain(raw) };
}
// token ids content/tokens.js has a kit for (setupUnitKit: tokens.kits[def.id]; anything else is {} or the generic kit)
const TOKMOD = await import(R('server/sim/content/tokens.js'));
game.tokenKitIds = Object.keys(TOKMOD.kits || {});
// the remake's id-keyed constant tables the Rust content reads instead of copying them (sim/content/ids.rs): a balance
// change that edits them in JS reaches the Rust side by re-running this script
const PROF = await import(R('server/sim/professions.js'));
const EH = await import(R('server/sim/content/enemies/helpers.js'));
game.jsTables = {
  subProfessions: [...(PROF.KNOWN_SUBPROFESSIONS || [])],
  enemyAttackSkillClip: plain(EH.ENEMY_ATTACK_SKILL_CLIP || {}),
  stealthRestoreByKey: plain(EH.STEALTH_RESTORE_BY_KEY || {}),
  duckStealthRestore: EH.DUCK_STEALTH_RESTORE ?? null,
  tokenIds: plain(TOKMOD.TOKEN_IDS || {}),
  // leaders: enemy key → kit function name (bosses.js BOSS_KITS, regulation-bosses.js REGULATION_BOSS_KITS), the 自缚 list,
  // the attack-class skill clips and the PLUS_STRIKE list
  bossKits: Object.fromEntries([...Object.entries(BOSSES.BOSS_KITS || {}), ...Object.entries(REG_BOSSES.REGULATION_BOSS_KITS || {})].map(([k, f]) => [k, f.name])),
  bossSelfBound: [...(BOSSES.SELF_BOUND || [])],
  bossAttackSkillClip: plain(BOSSES.ATTACK_SKILL_CLIP || {}),
  bossQuintusClip: plain(BOSSES.QUINTUS_CLIP || {}),
};
// the wave templates of the boss rounds (bosses.js templateOf: branches / extraRoutes / patrol routes)
game.waves = Object.fromEntries(ds.waveIds().map((id) => [id, ds.getWave(id)]).filter(([, w]) => w && Array.isArray(w.spawns) && w.spawns.some((x) => x && x.tag === 'boss')).map(([id, w]) => [id, plain(w)]));
// the boss rounds of the env's mode (finalAssault.js / gamedata.js, solo): every leader's pool HP for one player, the
// hidden-core gate, the boss clock (overtime drain) and the level times — the ECON_TEACH path (src/teach.rs) reads them
const FA = await import(R('server/match/finalAssault.js'));
const bossIds = Object.keys(data.bosses || {});
game.bossRules = {
  poolHp: Object.fromEntries(bossIds.map((id) => [id, FA.bossPoolHp(gd, id, 1)])),
  // co-op: the pool for 1–4 players alive at the fight's start (index n − 1); solo files have none
  poolHpN: COOP ? Object.fromEntries(bossIds.map((id) => [id, [1, 2, 3, 4].map((n) => FA.bossPoolHp(gd, id, n))])) : null, modeId: MODE,
  hiddenCore: gd.hiddenCore, difficulty: gd.difficulty, isSolo: !!gd.isSolo, bossRound: gd.bossRound, hiddenRound: gd.hiddenRound ?? null,
  timeScale: gd.combatTimeScale, overtimeAfterReal: gd.bossOvertimeAfterReal, overtimeDrainReal: gd.bossOvertimeDrainReal,
  levelTime: Object.fromEntries([gd.bossRound, gd.hiddenRound].filter((r) => r != null).map((r) => [r, gd.bossLevelTime(r)])),
  enemyScale: Object.fromEntries([gd.bossRound, gd.hiddenRound].filter((r) => r != null).map((r) => [r, gd.enemyScale(r)])),
};
// the version's battle rules (data config.version.rules: deployOrder …)
game.versionRules = plain(data.raw?.config?.version?.rules ?? data.config?.version?.rules ?? {});
// DataSource.regulationLayers (simdata.js, 0.4.1): config.version.family 'regulation' — a 规程 `noStack` bond (game.bonds
// noStack) takes no layers in battle (players.js input, economy.js addLayers / addTempLayers / effectiveBondLayers)
game.regulationLayers = ds.regulationLayers === undefined ? null : !!ds.regulationLayers;
// 补位 stand-ins: getStandIn(id) of every chess that has one (a chess missing here has none: getChess falls back)
const standIns = {};
for (const id of Object.keys(data.chess)) { const d = ds.getStandIn(id); if (d) standIns[id] = withKit(d); }
// 自选 picks (--diy): getDiy(slot, pick, potential) under its cache key (null = an illegal pick) and the summons of each
// legal one (getToken(id, def.id, def.loadout) → getDiyToken, cache key with the owner form def.tokenOwner)
const diy = {}, diyTokens = {};
if (diyArg) {
  const D = await import(R('shared/diy.js'));
  let picks;
  if (diyArg === 'all') {
    picks = [];
    for (const s of D.diySlotIds(ds)) {
      const sl = D.diySlot(s, ds);
      for (const rec of [sl.normal, sl.golden]) for (const charId of D.diyPool(sl.tier, { data: ds })) for (let si = 0; si < 3; si++) picks.push({ chessId: rec.chessId, charId, skillIndex: si, uniEquipId: null });
    }
  } else {
    picks = JSON.parse(fs.readFileSync(diyArg, 'utf8'));
    if (picks && !Array.isArray(picks) && picks.tiers) {
      // a tools/gen_diy.mjs table (ECON_DIY): every candidate in every slot the bring can give it, both forms
      const tab = picks; picks = [];
      for (const [t, v] of Object.entries(tab.tiers)) for (const s of v.slots.slice(0, tab.bringLimits?.[t] ?? 0)) {
        const sl = D.diySlot(s, ds);
        // an owned pick at the seat's potential (--potential), a prototype at none (cultivationOf: null → 6)
        for (const c of v.cands) { const k = c.forms[0].kept; for (const rec of [sl.normal, sl.golden]) picks.push({ chessId: rec.chessId, charId: k.charId, skillIndex: k.skillIndex, uniEquipId: k.uniEquipId, potential: c.proto || POT == null ? 6 : POT }); }
      }
    }
  }
  const part = (v) => (v ?? '');
  for (const p of picks) {
    const pick = { charId: p.charId, skillIndex: p.skillIndex ?? null, uniEquipId: p.uniEquipId ?? null };
    const pot = Number.isInteger(p.potential) && p.potential >= 1 && p.potential <= 6 ? p.potential : 6;
    const d = ds.getDiy(p.chessId, pick, pot);
    diy[`${p.chessId}|diy|${part(pick.charId)}|${part(pick.skillIndex)}|${part(pick.uniEquipId)}|p${pot}`] = d ? withKit(d) : null;
    if (!d) continue;
    const lo = d.loadout;
    for (const t of d.tokens || []) {
      const tid = t?.tokenId ?? t?.id ?? t;
      const td = ds.getToken(tid, d.id, lo);
      const tp = Number.isInteger(lo.potential) && lo.potential >= 1 && lo.potential <= 6 ? lo.potential : 6;
      if (td) diyTokens[`${tid}|diy|${part(d.tokenOwner)}|${part(lo.diy.skillIndex)}|${part(lo.diy.uniEquipId)}|p${tp}`] = plain(td);
    }
  }
}
fs.writeFileSync(out, JSON.stringify({ loadoutSha: sha, loadouts, cultivation, chess, tokens, enemies, stages, cultivate, game, standIns, diy, diyTokens, ...(POT != null ? { potential: POT } : {}) }));
console.log(`wrote ${out}: ${Object.keys(chess).length} chess defs, ${Object.keys(tokens).length} token defs, ${Object.keys(enemies).length} enemies, ${Object.keys(stages).length} stages, ${Object.keys(standIns).length} stand-ins, ${Object.keys(diy).length} 自选 defs (${Object.keys(diyTokens).length} summons)`);
