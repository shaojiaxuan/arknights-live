/**
 * 一键从 ArknightsGameData 同步全量卫戍协议（act3autochess）静态数据，支持多版本共存：
 *  - 最新版本（如 V3_1_1）写入 `data/` 顶层作为默认数据（供实时监听与新对局使用）；
 *  - 历史版本（如 V3_1）归档到 `data/versions/<ver>/`，并生成 `data/versions.json` 清单，
 *    确保旧版本录包（`records/*.jsonl`）在棋子编号重排或特质/盟约改版后依然准确回放与复盘。
 *
 * 用法：
 *   node scripts/sync-gamedata.js [ArknightsGameData 根目录或 zh_CN/gamedata 目录]
 */
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const { exportCovenants } = require('./export-covenants');
const { exportRoutes } = require('./export-routes');

const ROOT = path.resolve(__dirname, '..');
const DATA_DIR = path.join(ROOT, 'data');
const ACTIVITY_ID = 'act3autochess';

const KNOWN_RELEASES = {
  V3_1: '2026-11-01T00:00:00+08:00',
  V3_1_1: '2026-12-03T00:00:00+08:00',
};

const TYPE_NAMES = {
  FLY: '飞行',
  TIMES: '频次',
  ELEMENT: '元素',
  DOT: '持续',
  INVISIBLE: '隐匿',
  REFLECTION: '折射',
  CRITIC: '致命',
  REBORN: '复苏',
  SPECIAL: '特异',
};
const TYPE_ORDER = ['FLY', 'TIMES', 'ELEMENT', 'DOT', 'INVISIBLE', 'REFLECTION', 'CRITIC', 'REBORN', 'SPECIAL'];
const BOSS_ENEMIES = {
  1: '9013_acstmk', 2: '9017_achunt', 3: '9021_acduml', 4: '1521_dslily',
  6: '9032_aclionk', 7: '9033_acdeer', 8: '9013_acstmk_2', 9: '9017_achunt_2',
  10: '9021_acduml_2', 11: '9029_acfnc', 12: '9035_acspider', 13: '9037_aceel',
  14: '9029_acfnc_2', 15: '9035_acspider_2', 16: '9037_aceel_2', 17: '2124_dyjsfg',
};

function resolveGameDataDir(arg) {
  const envDir = process.env.AK_GAMEDATA_DIR || '';
  const raw = arg || envDir;
  const candidates = raw
    ? [raw, path.join(raw, 'zh_CN', 'gamedata')]
    : [
        path.resolve(ROOT, '..', 'ArknightsGameData', 'zh_CN', 'gamedata'),
        path.resolve(ROOT, '..', 'arknights', 'ArknightsGameData', 'zh_CN', 'gamedata'),
        path.resolve(ROOT, '..', 'arknights', 'ArknightsGameData-master', 'zh_CN', 'gamedata'),
      ];
  for (const dir of candidates) {
    if (fs.existsSync(path.join(dir, 'excel', 'activity_table.json'))) {
      return path.resolve(dir);
    }
  }
  throw new Error(`找不到 activity_table.json，请传入路径或设置 AK_GAMEDATA_DIR。尝试路径：${candidates.join(' | ')}`);
}

function compareVersions(a, b) {
  const pa = a.replace(/^V/i, '').split('_').map(Number);
  const pb = b.replace(/^V/i, '').split('_').map(Number);
  const n = Math.max(pa.length, pb.length);
  for (let i = 0; i < n; i++) {
    const da = Number.isFinite(pa[i]) ? pa[i] : 0;
    const db = Number.isFinite(pb[i]) ? pb[i] : 0;
    if (da !== db) return da - db;
  }
  return a.localeCompare(b);
}

function plainSkill(text) {
  return String(text || '')
    .replace(/<[@$][^<>]*>|<\/>/g, '')
    .replace(/\{@[^}]*\}/g, '')
    .replace(/\\n/g, '\n')
    .trim();
}

function plainItem(text) {
  return String(text || '')
    .replace(/<[@$][^<>]*>|<\/>/g, '')
    .replace(/\\n/g, '\n')
    .trim();
}

function readGitCommitDate(gamedataDir) {
  const repoDir = path.resolve(gamedataDir, '..', '..');
  if (!fs.existsSync(path.join(repoDir, '.git'))) return null;
  try {
    return execFileSync('git', ['-C', repoDir, 'log', '-1', '--format=%cI'], {
      encoding: 'utf8',
      windowsHide: true,
    }).trim() || null;
  } catch {
    return null;
  }
}

function buildChessIdMap(verData, verName, chars) {
  const charShop = verData.charShopChessDatas || {};
  const parentShopByGolden = new Map();
  for (const [k, s] of Object.entries(charShop)) {
    if (s.goldenChessId) parentShopByGolden.set(s.goldenChessId, { key: k, shop: s });
  }

  const chess = {};
  const identifier = {};

  for (const [key, c] of Object.entries(verData.charChessDataDict || {})) {
    const ownShop = charShop[key];
    const parent = !ownShop ? parentShopByGolden.get(key) : null;
    const shop = ownShop || parent?.shop || null;
    const charId = shop?.charId || null;
    const backupCharId = shop?.backupCharId && shop.backupCharId !== charId ? shop.backupCharId : undefined;
    const name = charId ? (chars[charId]?.name || null) : null;
    const entry = {
      kind: 'char',
      identifier: c.identifier,
      charId,
      ...(backupCharId ? { backupCharId } : {}),
      name,
      upgradeChessId: c.upgradeChessId ?? null,
      upgradeNum: c.upgradeNum ?? 0,
      equipSlotNum: c.equipSlotNum ?? 0,
      bondIds: Array.isArray(c.bondIds) ? c.bondIds : [],
      desc: c.desc ?? null,
      shopLevelSortId: ownShop ? (ownShop.shopLevelSortId ?? null) : null,
      chessLevel: ownShop ? (ownShop.chessLevel ?? null) : null,
      ...(parent && name ? { nameSource: `inherited_from:${parent.key}` } : {}),
    };
    chess[key] = entry;
    identifier[String(c.identifier)] = key;
  }

  for (const [key, t] of Object.entries(verData.trapChessDataDict || {})) {
    const charId = t.charId || null;
    const name = charId ? (chars[charId]?.name || null) : null;
    chess[key] = {
      kind: 'item',
      identifier: t.identifier,
      charId,
      name,
      upgradeChessId: t.upgradeChessId ?? null,
      itemType: t.itemType ?? 'EQUIP',
      purchasePrice: t.purchasePrice ?? 0,
      giveBondId: t.giveBondId ?? null,
      desc: null,
    };
    identifier[String(t.identifier)] = key;
  }

  const bond = {};
  for (const [bid, b] of Object.entries(verData.bondInfoDict || {})) {
    bond[bid] = { identifier: b.identifier, name: b.name };
  }

  return {
    source: `ArknightsGameData/zh_CN/gamedata/excel (activity_table.${verName})`,
    mode: ACTIVITY_ID,
    version: verName,
    counts: {
      chess: Object.keys(chess).length,
      bond: Object.keys(bond).length,
    },
    chess,
    identifier,
    bond,
  };
}

function buildItemEffects(verData, chars) {
  const out = {};
  const effects = verData.effectInfoDataDict || {};
  const traps = Object.entries(verData.trapChessDataDict || {}).sort((a, b) => a[1].identifier - b[1].identifier);
  for (const [, t] of traps) {
    const eff = t.effectId ? effects[t.effectId] : null;
    const name = (t.charId && chars[t.charId]?.name) || eff?.effectName || t.chessId;
    const desc = plainItem(eff?.effectDesc);
    const consume = desc.includes('装备时销毁');
    out[String(t.identifier)] = {
      consume,
      desc,
      effectId: t.effectId || '',
      effectName: eff?.effectName || name,
      name,
    };
  }
  return out;
}

function buildSkillInfo(verData, bandDict) {
  const out = {};
  const bandList = verData.bandDataListDict || {};
  for (const [id, v] of Object.entries(verData.skillInfoDataDict || {})) {
    const desc = plainSkill(v.skillDesc);
    if (!desc) continue;
    const first = desc.split('\n')[0];
    const m = /^【(.+?)】$/.exec(first.trim());
    const name = m ? m[1].replace(/-(未解锁|\d+级)$/, '') : first.replace(/[【】]/g, '');
    const bandName = v.bandId ? bandDict[v.bandId]?.bandName?.trim() : '';
    const totalHp = v.bandId && typeof bandList[v.bandId]?.totalHp === 'number' && bandList[v.bandId].totalHp > 0
      ? bandList[v.bandId].totalHp
      : undefined;
    out[id] = {
      n: name,
      ...(bandName ? { b: bandName } : {}),
      ...(v.bandId ? { bid: v.bandId } : {}),
      ...(totalHp != null ? { hp: totalHp } : {}),
      t: v.skillType ?? '',
      c: v.skillCost ?? 0,
      k: v.skillAvailCount ?? 0,
      d: desc.split('\n').slice(1).join('\n').trim(),
    };
  }
  return out;
}

function buildAttributionRules(verData, chars) {
  const bondByName = new Map();
  for (const [bid, b] of Object.entries(verData.bondInfoDict || {})) {
    if (b?.name) bondByName.set(b.name, bid);
  }

  const garrisons = {};
  const keepGarrison = (g) => {
    if (!g) return false;
    const ef = g.effectType || '';
    const et = g.eventType || '';
    if (ef === 'GAIN_BUFF') return false;
    return /BOND|LAYER|FRONT_SAME|TRIGGER_ANOTHER|TRIGGER_FRONT|CONVERT_TEMP/i.test(ef)
      || (et === 'IN_BATTLE' && ef === 'ADD_BOND')
      || /层数|叠加/.test(g.garrisonDesc || '');
  };
  for (const [gid, g] of Object.entries(verData.garrisonDataDict || {})) {
    if (!keepGarrison(g)) continue;
    const bb = {};
    for (const item of g.blackboard || []) {
      if (!item?.key) continue;
      bb[item.key] = item.valueStr != null ? item.valueStr : item.value;
    }
    garrisons[gid] = {
      eventType: g.eventType || '',
      effectType: g.effectType || '',
      bb,
      desc: plainItem(g.garrisonDesc),
    };
  }

  const chessGarrisons = {};
  for (const c of Object.values(verData.charChessDataDict || {})) {
    const ids = (c.garrisonIds || []).filter((gid) => Boolean(garrisons[gid]));
    if (ids.length) chessGarrisons[String(c.identifier)] = ids;
  }

  const effects = verData.effectInfoDataDict || {};
  const giveBondItems = {};
  const canGiveBondItems = [];
  const stackItems = {};
  for (const t of Object.values(verData.trapChessDataDict || {})) {
    const idStr = String(t.identifier);
    if (t.giveBondId) giveBondItems[idStr] = t.giveBondId;
    if (t.canGiveBond) canGiveBondItems.push(t.identifier);
    const eff = t.effectId ? effects[t.effectId] : null;
    const desc = plainItem(eff?.effectDesc);
    const name = (t.charId && chars[t.charId]?.name) || eff?.effectName || t.chessId;
    if (/装备时销毁/.test(desc) && /盟约层数\+(\d+)/.test(desc)) {
      const m = /盟约层数\+(\d+)/.exec(desc);
      stackItems[idStr] = {
        name,
        effectId: t.effectId || '',
        timing: 'on_equip',
        count: Number(m[1]),
        requiresActive: !/无需激活/.test(desc),
      };
    } else if (/休整期结束时/.test(desc) && /盟约层数\+(\d+)/.test(desc)) {
      const m = /盟约层数\+(\d+)/.exec(desc);
      stackItems[idStr] = {
        name,
        effectId: t.effectId || '',
        timing: 'prep_fin',
        count: Number(m[1]),
        requiresActive: !/无需激活/.test(desc),
      };
    } else if (/临时层数\+(\d+)/.test(desc)) {
      const m = /临时层数\+(\d+)/.exec(desc);
      const cap = /最多叠加(\d+)层/.exec(desc);
      stackItems[idStr] = {
        name,
        effectId: t.effectId || '',
        timing: 'in_battle_temp',
        count: Number(m[1]),
        ...(cap ? { maxPerBattle: Number(cap[1]) } : {}),
        requiresActive: !/无需激活/.test(desc),
      };
    }
  }
  canGiveBondItems.sort((a, b) => a - b);

  // 助力盟约休整期结束固定叠层
  const deputDesc = plainItem(effects.bondeffect_deput?.effectDesc);
  const d1 = /休整期结束时[^+]*\+(\d+)/.exec(deputDesc);
  const d2 = /(\d+)名不同【助力】干员>改为层数\+(\d+)/.exec(deputDesc);
  const deputyBond = {
    bondId: 'deputShip',
    tier1: d1 ? Number(d1[1]) : 2,
    tier2: d2 ? Number(d2[2]) : 4,
    tier2Count: d2 ? Number(d2[1]) : 3,
  };

  // 投资人盟约：获得时（SERVER_GAIN）类特质触发次数倍率（如 0 层 2 次、100 层 3 次）
  const investTiers = [];
  for (const b of verData.effectBuffInfoDataDict?.bondeffect_invest || []) {
    if (b?.key !== 'bond_layer_char_garrison_bonus') continue;
    let ev = '';
    let minStack = 0;
    let count = 0;
    for (const item of b.blackboard || []) {
      if (item?.key === 'event') ev = item.valueStr || '';
      else if (item?.key === 'layer' && typeof item.value === 'number') minStack = item.value;
      else if (item?.key === 'count' && typeof item.value === 'number') count = item.value;
    }
    if (ev === 'SERVER_GAIN' && count > 1) {
      investTiers.push({ minStack, count });
    }
  }
  investTiers.sort((a, b) => a.minStack - b.minStack);
  const investBond = {
    bondId: 'investShip',
    tiers: investTiers.length ? investTiers : [{ minStack: 0, count: 2 }, { minStack: 100, count: 3 }],
  };

  // 策略叠层规则（主动/战斗开始/阵亡/额外触发）
  const bands = {};
  for (const [sid, s] of Object.entries(verData.skillInfoDataDict || {})) {
    const desc = plainSkill(s.skillDesc);
    if (!/层数|叠加|额外触发|触发该干员的/.test(desc)) continue;
    const first = desc.split('\n')[0];
    const nm = /^【(.+?)】$/.exec(first.trim());
    const name = nm ? nm[1].replace(/-(未解锁|\d+级)$/, '') : first.replace(/[【】]/g, '');
    if (/拖拽使用/.test(desc) && /已激活的所有盟约层数\+(\d+)/.test(desc)) {
      bands[sid] = { name, timing: 'active_target', count: Number(/已激活的所有盟约层数\+(\d+)/.exec(desc)[1]) };
    } else if (/拖拽使用/.test(desc) && /出售/.test(desc) && /等同于该干员等阶的层数/.test(desc)) {
      bands[sid] = { name, timing: 'active_sell', count: 1 };
    } else if (/拖拽使用/.test(desc) && /休整期结束时/.test(desc) && /额外触发一次/.test(desc)) {
      bands[sid] = { name, timing: 'extra_prep_fin', count: 1 };
    } else if (/拖拽使用/.test(desc) && /触发该干员的<获得时>类特质/.test(desc)) {
      bands[sid] = { name, timing: 'trigger_gain', count: 1 };
    } else if (/战斗开始时/.test(desc) && /不同等阶.*随机/.test(desc) && /层数\+(\d+)/.test(desc)) {
      bands[sid] = { name, timing: 'battle_start_random', count: Number(/层数\+(\d+)/.exec(desc)[1]) };
    } else if (/【阿戈尔】干员被击倒时/.test(desc)) {
      bands[sid] = { name, timing: 'in_battle_death', count: 1, bondId: 'egirShip' };
    }
  }

  // 团队盟誓（BUFF_GAIN）
  const allyBuffs = {};
  for (const [eid, e] of Object.entries(effects)) {
    if (e.effectType !== 'BUFF_GAIN') continue;
    const desc = plainItem(e.effectDesc);
    const m = /层数\+(\d+)/.exec(desc);
    if (!m) continue;
    const bonds = [];
    for (const bm of desc.matchAll(/【([^】]+)】/g)) {
      const bid = bondByName.get(bm[1]);
      if (bid) bonds.push(bid);
    }
    if (bonds.length) {
      allyBuffs[eid] = { name: e.effectName || eid, bonds, count: Number(m[1]) };
    }
  }

  // 干员基础售出价
  const sellPrices = {};
  for (const [lv, arr] of Object.entries(verData.shopCharChessInfoData || {})) {
    if (!Array.isArray(arr)) continue;
    const normal = arr.find((x) => !x.isGolden)?.chessSoldPrice ?? 1;
    const golden = arr.find((x) => x.isGolden)?.chessSoldPrice ?? normal;
    sellPrices[lv] = { normal, golden };
  }

  return {
    version: 1,
    chessGarrisons,
    garrisons,
    giveBondItems,
    canGiveBondItems,
    stackItems,
    deputyBond,
    investBond,
    bands,
    allyBuffs,
    sellPrices,
  };
}

function buildEnemyPool(verData) {
  const randDict = verData.specialEnemyRandomTypeDict || {};
  const types = {};
  for (const code of TYPE_ORDER) {
    const row = randDict[code];
    if (!row) continue;
    types[code] = {
      code,
      name: TYPE_NAMES[code] || code,
      countMulti: typeof row.count === 'number' && row.count > 0 ? row.count : null,
      countSingle: typeof row.countSingle === 'number' && row.countSingle > 0 ? row.countSingle : null,
    };
  }
  const groups = Object.values(verData.specialEnemyInfoDict || {}).map((info) => ({
    t: info.type,
    h: info.isInFirstHalf ? 1 : 0,
    s: info.specialEnemyKey,
    n: Array.isArray(info.attachedNormalEnemyKeys) ? info.attachedNormalEnemyKeys : [],
    e: Array.isArray(info.attachedEliteEnemyKeys) ? info.attachedEliteEnemyKeys : [],
  }));
  const modes = {};
  for (const [modeId, m] of Object.entries(verData.modeDataDict || {})) {
    const b = verData.battleDataDict?.[modeId] || {};
    const rounds = Object.keys(b).map(Number).filter((r) => Number.isFinite(r));
    const bossRounds = new Set(rounds.filter((r) => (b[String(r)] || []).some((e) => Boolean(e.bossId))));
    const normalRounds = rounds.filter((r) => !bossRounds.has(r));
    modes[modeId] = {
      single: m.modeType === 'SINGLE',
      normalMax: normalRounds.length ? Math.max(...normalRounds) : 13,
    };
  }
  return { version: 1, typeOrder: TYPE_ORDER, types, groups, modes };
}

function buildEffectInfo(allVersionsObj, enemyNames) {
  const out = {};
  for (const verName of Object.keys(allVersionsObj).sort(compareVersions)) {
    const ver = allVersionsObj[verName];
    const dict = ver?.effectInfoDataDict || {};
    const buffs = ver?.effectBuffInfoDataDict || {};
    for (const [id, v] of Object.entries(dict)) {
      if (!v?.effectName) continue;
      let enemyId;
      let coin;
      for (const entry of buffs[id] || []) {
        for (const bb of entry.blackboard || []) {
          if (bb.key === 'enemy_id' && bb.valueStr) enemyId = bb.valueStr;
          if (bb.key === 'coin' && typeof bb.value === 'number') coin = bb.value;
        }
      }
      out[id] = {
        n: v.effectName,
        d: (v.effectDesc || '').replace(/<[@$][^<>]*>|<\/>/g, ''),
        t: v.effectType,
        ...(enemyId ? { e: enemyId, en: enemyNames[enemyId] } : {}),
        ...(coin != null ? { coin } : {}),
      };
    }
  }
  return out;
}

function buildBosses(verData, verName, gamedataDir, enemyNames) {
  const bosses = {};
  for (const round of [14, 15]) {
    for (const stage of verData.battleDataDict?.mode_multi_abyss?.[round] || []) {
      const id = stage.bossId;
      const suffix = BOSS_ENEMIES[id.slice(5)];
      if (!suffix) continue;
      const enemyId = 'enemy_' + suffix;
      const levelPath = path.join(gamedataDir, 'levels', stage.levelId.toLowerCase() + '.json');
      if (fs.existsSync(levelPath)) {
        const level = JSON.parse(fs.readFileSync(levelPath, 'utf8'));
        if (!level.enemyDbRefs.some((e) => e.id === enemyId)) {
          throw new Error(`${id}: enemy ${enemyId} missing from ${stage.levelId}`);
        }
      }
      bosses[id] = { round, enemyId, name: enemyNames[enemyId] || enemyId, level: stage.levelId };
    }
  }
  return { activityId: ACTIVITY_ID, version: verName, bosses };
}

function buildModeEnemies(allVersionsObj, effectInfo, enemyNames) {
  const ids = new Set();
  const walk = (o) => {
    if (typeof o === 'string') {
      for (const tok of o.split(/[,|;\s]+/)) {
        if (/^enemy_\d+[a-z0-9_]*$/i.test(tok) && enemyNames[tok]) ids.add(tok);
      }
      return;
    }
    if (Array.isArray(o)) { o.forEach(walk); return; }
    if (o && typeof o === 'object') Object.values(o).forEach(walk);
  };
  for (const ver of Object.values(allVersionsObj)) {
    for (const key of ['enemyInfoDict', 'specialEnemyInfoDict', 'stageDatasDict', 'bossInfoDict', 'effectBuffInfoDataDict']) {
      walk(ver?.[key]);
    }
  }
  for (const v of Object.values(effectInfo)) if (v.e) ids.add(v.e);
  const prevPath = path.join(DATA_DIR, 'mode-enemies.json');
  if (fs.existsSync(prevPath)) {
    for (const e of JSON.parse(fs.readFileSync(prevPath, 'utf8'))) {
      if (e?.id) ids.add(e.id);
    }
  }
  return [...ids].sort().map((id) => ({ id, name: enemyNames[id] || '' }));
}

function main() {
  const gamedataDir = resolveGameDataDir(process.argv[2]);
  const excelDir = path.join(gamedataDir, 'excel');
  console.log(`数据源：${gamedataDir}`);

  const activity = JSON.parse(fs.readFileSync(path.join(excelDir, 'activity_table.json'), 'utf8'));
  const chars = JSON.parse(fs.readFileSync(path.join(excelDir, 'character_table.json'), 'utf8'));
  const enemyBook = JSON.parse(fs.readFileSync(path.join(excelDir, 'enemy_handbook_table.json'), 'utf8'));

  const allVersionsObj = activity.activity?.AUTOCHESS?.[ACTIVITY_ID];
  if (!allVersionsObj || !Object.keys(allVersionsObj).length) {
    throw new Error(`activity_table.json 缺少 AUTOCHESS.${ACTIVITY_ID}`);
  }
  const versionNames = Object.keys(allVersionsObj).sort(compareVersions);
  const latest = versionNames[versionNames.length - 1];
  const bandDict = activity.autoChessData?.bandDataDict || {};

  // 1. 全量干员名 & 敌人名
  const charNames = {};
  for (const [id, v] of Object.entries(chars)) {
    if (/^char_/.test(id) && v?.name) charNames[id] = v.name;
  }
  fs.writeFileSync(path.join(DATA_DIR, 'char-names.zh_CN.json'), JSON.stringify(charNames) + '\n', 'utf8');

  const enemyRaw = enemyBook.enemyData || enemyBook;
  const enemyNames = {};
  for (const [id, v] of Object.entries(enemyRaw)) {
    if (/^enemy_/.test(id) && v?.name) enemyNames[id] = v.name;
  }
  fs.writeFileSync(path.join(DATA_DIR, 'enemy-names.zh_CN.json'), JSON.stringify(enemyNames) + '\n', 'utf8');

  // 2. 合并型效果表、敌人清单与最新 Boss 表
  const effectInfo = buildEffectInfo(allVersionsObj, enemyNames);
  fs.writeFileSync(path.join(DATA_DIR, 'effect-info.zh_CN.json'), JSON.stringify(effectInfo) + '\n', 'utf8');

  const modeEnemies = buildModeEnemies(allVersionsObj, effectInfo, enemyNames);
  fs.writeFileSync(path.join(DATA_DIR, 'mode-enemies.json'), JSON.stringify(modeEnemies, null, 1) + '\n', 'utf8');

  const bosses = buildBosses(allVersionsObj[latest], latest, gamedataDir, enemyNames);
  fs.writeFileSync(path.join(DATA_DIR, 'bosses.zh_CN.json'), JSON.stringify(bosses, null, 2) + '\n', 'utf8');

  // 3. 逐版本导出版本敏感表（最新写 data/，历史写 data/versions/<ver>/）
  const prevManifestPath = path.join(DATA_DIR, 'versions.json');
  const prevReleases = {};
  if (fs.existsSync(prevManifestPath)) {
    try {
      const prev = JSON.parse(fs.readFileSync(prevManifestPath, 'utf8'));
      for (const item of prev.versions || []) {
        if (item?.version && item?.releasedAt) prevReleases[item.version] = item.releasedAt;
      }
    } catch { /* ignore */ }
  }
  const commitDate = readGitCommitDate(gamedataDir);
  const manifestVersions = [];

  for (const verName of versionNames) {
    const isLatest = verName === latest;
    const relDir = isLatest ? '.' : path.join('versions', verName).replace(/\\/g, '/');
    const outDir = isLatest ? DATA_DIR : path.join(DATA_DIR, 'versions', verName);
    fs.mkdirSync(outDir, { recursive: true });

    const verData = allVersionsObj[verName];
    const chessMap = buildChessIdMap(verData, verName, chars);
    const itemEffects = buildItemEffects(verData, chars);
    const covenants = exportCovenants(activity, ACTIVITY_ID, verName);
    const skillInfo = buildSkillInfo(verData, bandDict);
    const enemyPool = buildEnemyPool(verData);
    const attrRules = buildAttributionRules(verData, chars);
    // 同步自选编队干员的阵营归属盟约（来源于 vendor/stronghold-sim 对应版本的 backups.json）
    const spBackupsPath = path.join(ROOT, 'vendor', 'stronghold-sim', 'data', 'versions', `act3autochess-${verName.toLowerCase()}`, 'backups.json');
    if (fs.existsSync(spBackupsPath)) {
      try {
        const spBackups = JSON.parse(fs.readFileSync(spBackupsPath, 'utf8'));
        const diyOperatorBonds = {};
        for (const [cid, op] of Object.entries(spBackups?.diy?.operators || {})) {
          if (Array.isArray(op?.bonds) && op.bonds.length) diyOperatorBonds[cid] = op.bonds;
        }
        if (Object.keys(diyOperatorBonds).length) attrRules.diyOperatorBonds = diyOperatorBonds;
      } catch { /* ignore */ }
    }

    fs.writeFileSync(path.join(outDir, 'chess-id-map.zh_CN.json'), JSON.stringify(chessMap, null, 1) + '\n', 'utf8');
    fs.writeFileSync(path.join(outDir, 'item-effects.json'), JSON.stringify(itemEffects, null, 1) + '\n', 'utf8');
    fs.writeFileSync(path.join(outDir, 'covenants.zh_CN.json'), JSON.stringify(covenants, null, 1) + '\n', 'utf8');
    fs.writeFileSync(path.join(outDir, 'skill-info.zh_CN.json'), JSON.stringify(skillInfo, null, 1) + '\n', 'utf8');
    fs.writeFileSync(path.join(outDir, 'enemy-pool.json'), JSON.stringify(enemyPool) + '\n', 'utf8');
    fs.writeFileSync(path.join(outDir, 'attribution-rules.json'), JSON.stringify(attrRules, null, 1) + '\n', 'utf8');

    const releasedAt = KNOWN_RELEASES[verName] || prevReleases[verName] || (isLatest ? (commitDate || new Date().toISOString()) : '');
    manifestVersions.push({ version: verName, dir: relDir, releasedAt });
    console.log(
      `  [${verName}${isLatest ? ' · latest' : ' · archived'}] -> ${relDir}: ` +
      `chess=${chessMap.counts.chess}, items=${Object.keys(itemEffects).length}, ` +
      `bonds=${Object.keys(covenants).length}, skills=${Object.keys(skillInfo).length}, ` +
      `garrisons=${Object.keys(attrRules.garrisons).length}`,
    );
  }

  const manifest = {
    activityId: ACTIVITY_ID,
    latest,
    versions: manifestVersions,
  };
  fs.writeFileSync(prevManifestPath, JSON.stringify(manifest, null, 2) + '\n', 'utf8');

  // 4. 同步出怪路线（最新写入 data/routes.json；若检测到旧版 routes.json 则先归档，且绝不覆盖已有历史归档）
  const routesPath = path.join(DATA_DIR, 'routes.json');
  if (fs.existsSync(routesPath)) {
    try {
      const existing = JSON.parse(fs.readFileSync(routesPath, 'utf8'));
      const oldVer = existing?.gameVersion;
      if (oldVer && oldVer !== latest && versionNames.includes(oldVer)) {
        const archivePath = path.join(DATA_DIR, 'versions', oldVer, 'routes.json');
        if (!fs.existsSync(archivePath)) {
          fs.mkdirSync(path.dirname(archivePath), { recursive: true });
          fs.copyFileSync(routesPath, archivePath);
        }
      }
    } catch { /* ignore */ }
  }
  const { output: routeOut } = exportRoutes({
    root: ROOT,
    gameDataDir: gamedataDir,
    activity,
    version: latest,
    outFile: routesPath,
  });

  console.log(
    `同步完成：latest=${latest}，共 ${versionNames.length} 个版本；` +
    `charNames=${Object.keys(charNames).length}，enemyNames=${Object.keys(enemyNames).length}，` +
    `effects=${Object.keys(effectInfo).length}，modeEnemies=${modeEnemies.length}，` +
    `routes=${Object.keys(routeOut.levels).length} 关`,
  );
}

main();
