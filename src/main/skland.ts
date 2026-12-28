/**
 * 森空岛（Skland）卫戍协议官方战绩与赛季履历只读客户端。
 * 凭证仅保存在本地 userData/skland-auth.json（当前为本地明文 JSON，请勿分享该文件；常规用户发行版默认剥离本模块），
 * 不向渲染进程回传原始 cred；接口协议与签名算法参照开源社区公开的森空岛 v1.21.0 签名规范，完全可选。
 */

import * as crypto from 'node:crypto';
import * as fs from 'node:fs';
import * as path from 'node:path';

export const SKLAND_API_HOST = 'https://zonai.skland.com';

export interface SklandSignProfile {
  platform: number;
  signatureVersion: string;
  deviceId: string;
  apiVersion: string;
  build: string;
  language: string;
}

export const DEFAULT_SKLAND_PROFILE: SklandSignProfile = {
  platform: 1,
  signatureVersion: '1.21.0',
  deviceId: '',
  apiVersion: '2.2.0',
  build: '200200057',
  language: 'zh-hans-CN',
};

export interface SklandAuthRecord {
  cred: string;
  uid: string;
  nickName: string;
  channelMasterId?: string;
  updatedAt: string;
}

export interface SklandBondStat {
  id: string;
  name: string;
  layer: number | null;
  active: boolean;
}

export interface SklandRecordItem {
  initiator?: string;
  unknownResult?: boolean;
  lineup?: Array<{name:string;av:string;elite:boolean}>;
  id: string;
  date: string;
  ts: number;
  coinCost?: number;
  startTs?: number;
  endTs?: number;
  modeCode: string;
  modeLabel: string;
  difficultyLabel: string;
  success: boolean;
  passRound: number;
  strategyId: string;
  strategyName: string;
  bonds: SklandBondStat[];
  topBondName: string;
  topBondLayer: number | null;
  /** 常规与隐藏首领是否击杀（森空岛 acBossInfo），旧库记录为空 */
  bossKilled?: boolean;
  secretKilled?: boolean;
}

export interface SklandCareerSummary {
  playerName?: string;
  playerLevel?: number;
  avatarUrl?: string;
  maxMode?: string;
  totalTrophy?: number;
  totalBeLike?: number;
  platedCount: number;
  totalBadges: number;
  topTitles: Array<{ name: string; count: number | null }>;
}

export interface SklandGarrisonSummary {
  fetchedAt: string;
  uid: string;
  nickName: string;
  seasonId: string;
  seasonName: string;
  totalGames: number;
  wins: number;
  winRate: number;
  bestBondName: string;
  bestBondLayer: number;
  recent: SklandRecordItem[];
  career: SklandCareerSummary | null;
  /** 本次同步从接口拿到的局数（接口上限 100）；recent 为本机累积的全部战绩 */
  synced?: number;
  /** 本次同步新增入库的局数 */
  added?: number;
}

export interface SklandStatus {
  configured: boolean;
  uid: string;
  nickName: string;
  updatedAt: string;
  cached: SklandGarrisonSummary | null;
}

const MODE_LABELS: Record<string, string> = {
  LOCAL: '教学模式',
  SINGLE: '单人模拟',
  MULTI: '协同模拟',
};

const DIFF_LABELS: Record<string, [string, string?]> = {
  TRAINING: ['入门协议'],
  FUNNY: ['标准模拟', '1–4'],
  NORMAL: ['险境模拟', '5–8'],
  HARD: ['绝境模拟', '9–14'],
  ABYSS: ['终极模拟', '15–20'],
  FAST: ['极速模拟'],
};

const NO_STACK_BONDS = new Set(['maniShip', 'emptyShip', 'soloShip', 'suntShip']);

export function plainSklandText(value: unknown): string {
  if (value == null || typeof value === 'object') return '';
  return String(value)
    .replace(/\\n/g, '\n')
    .replace(/<[@$][^<>]*>|<\/>/g, '')
    .replace(/<\/?[a-zA-Z][a-zA-Z0-9:-]*(?:\s[^<>]*)?\/?>/g, '')
    .trim();
}

export function generateSklandSign(
  token: string,
  pathname: string,
  queryOrBody: string,
  timestampSec: number,
  profile: Partial<SklandSignProfile> = {},
): { sign: string; timestamp: string } {
  const cfg = { ...DEFAULT_SKLAND_PROFILE, ...profile };
  const ts = String(Math.floor(timestampSec));
  const headerForSign = {
    platform: String(cfg.platform),
    timestamp: ts,
    dId: cfg.deviceId || '',
    vName: cfg.signatureVersion,
  };
  const signSource = pathname + queryOrBody + ts + JSON.stringify(headerForSign);
  const hex = crypto.createHmac('sha256', token || '').update(signSource, 'utf8').digest('hex');
  const sign = crypto.createHash('md5').update(hex, 'utf8').digest('hex');
  return { sign, timestamp: ts };
}

export type SklandEndpointType =
  | 'refresh'
  | 'binding'
  | 'garrison_resource'
  | 'garrison_history'
  | 'garrison_career';

export function buildSklandEndpoint(
  type: SklandEndpointType,
  params: Record<string, string | number | undefined | null> = {},
  uid = '',
): { url: string; pathname: string; query: string } {
  const qs = (obj: Record<string, string | number | undefined | null>) =>
    new URLSearchParams(
      Object.entries(obj)
        .filter(([, v]) => v !== undefined && v !== null && String(v) !== '')
        .map(([k, v]) => [k, String(v)]),
    ).toString();

  let pathname = '';
  let query = '';
  if (type === 'refresh') {
    pathname = '/api/v1/auth/refresh';
  } else if (type === 'binding') {
    pathname = '/api/v1/game/player/binding';
  } else if (type === 'garrison_resource') {
    pathname = '/api/v1/game/garrison/guide/resource';
    query = qs({ seasonId: params.seasonId, versionId: params.versionId });
  } else if (type === 'garrison_history') {
    pathname = '/api/v1/game/garrison/guide/history-log';
    query = qs({ seasonId: params.seasonId });
  } else if (type === 'garrison_career') {
    pathname = '/api/ms/game/arknights/garrison/info';
    query = qs({ uid, activityId: params.seasonId });
  }
  const url = `${SKLAND_API_HOST}${pathname}${query ? `?${query}` : ''}`;
  return { url, pathname, query };
}

function indexByKey(raw: unknown, key: string): Record<string, any> {
  if (Array.isArray(raw)) {
    const map: Record<string, any> = {};
    for (const item of raw) {
      if (item && typeof item === 'object' && item[key] != null) {
        map[String(item[key])] = item;
      }
    }
    return map;
  }
  if (raw && typeof raw === 'object') return raw as Record<string, any>;
  return {};
}

function formatDateCn(tsRaw: unknown): { date: string; ts: number } {
  const n = Number(tsRaw);
  if (!Number.isFinite(n) || n <= 0) return { date: '', ts: 0 };
  const ms = n < 1e12 ? n * 1000 : n;
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return { date: '', ts: 0 };
  const p = (v: number) => String(v).padStart(2, '0');
  return {
    date: `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`,
    ts: ms,
  };
}

function decodeSklandRoot(data: any): any {
  if (!data || typeof data !== 'object') return null;
  if (typeof data.content === 'string' && data.content.length > 0) {
    try {
      return JSON.parse(Buffer.from(data.content, 'base64').toString('utf8'));
    } catch {
      return null;
    }
  }
  return data;
}

function bossKills(info: unknown): { bossKilled?: boolean; secretKilled?: boolean } {
  const list = Array.isArray(info) ? info : info && typeof info === 'object' ? [info] : [];
  if (!list.length) return {};
  const truthy = (v: unknown) => v === true || Number(v) === 1 || String(v).toLowerCase() === 'true';
  let bossKilled = false,
    secretKilled = false;
  for (const e of list as any[]) {
    if (!e || typeof e !== 'object' || !truthy(e.isKilled)) continue;
    if (truthy(e.isHidden)) secretKilled = true;
    else bossKilled = true;
  }
  return { bossKilled, secretKilled };
}

export function decodeSklandCareer(data: any): any {
  if (!data || typeof data !== 'object') return null;
  let obj = data;
  if (typeof data.content === 'string' && data.content.length > 0) {
    try {
      obj = JSON.parse(Buffer.from(data.content, 'base64').toString('utf8'));
    } catch {
      return null;
    }
  }
  return obj?.career && typeof obj.career === 'object' ? obj.career : null;
}

export function normalizeSklandSummary(args: {
  uid: string;
  nickName: string;
  seasonId: string;
  records: any[];
  resource: any;
  careerRaw?: any;
  localBondNames?: Map<string, string>;
}): SklandGarrisonSummary {
  const resource = args.resource && typeof args.resource === 'object' ? args.resource : {};
  const strategies = indexByKey(resource.strategies, 'strategyId');
  const bondsMap = indexByKey(resource.bonds, 'bondId');
  const seasons = Array.isArray(resource.seasons) ? resource.seasons : [];
  const seasonEntry = seasons.find((s: any) => String(s?.seasonId) === String(args.seasonId));
  const seasonName = plainSklandText(seasonEntry?.name) || args.seasonId || '当前赛季';

  const normalized: SklandRecordItem[] = [];
  let wins = 0;
  let bestBondName = '';
  let bestBondLayer = 0;

  for (const raw of Array.isArray(args.records) ? args.records : []) {
    if (!raw || typeof raw !== 'object') continue;
    const modeCode = String(raw.modeType ?? '');
    const diffCode = modeCode === 'LOCAL' ? 'TRAINING' : String(raw.modeDifficulty ?? '');
    const modeLabel = MODE_LABELS[modeCode] || modeCode || '卫戍协议';
    const [dLabel, soloRange] = DIFF_LABELS[diffCode] || [diffCode || '模拟'];
    const difficultyLabel = modeCode === 'SINGLE' && args.seasonId === 'act3autochess' && soloRange
      ? `规程 ${soloRange}`
      : dLabel;
    const success = raw.completeState === true || Number(raw.completeState) === 1;
    if (success) wins++;

    const strategyId = String(raw.bandId ?? '');
    const strategyName = plainSklandText(strategies[strategyId]?.name) || strategyId || '未知策略';

    const bonds: SklandBondStat[] = [];
    for (const b of Array.isArray(raw.bondInfo) ? raw.bondInfo : []) {
      const id = String(b?.bondId ?? '').trim();
      if (!id) continue;
      const active = b?.activate === true || Number(b?.activate) > 0;
      const layerNum = Number(b?.layer);
      const layer = b?.layer != null && Number.isFinite(layerNum) && layerNum >= 0 && !NO_STACK_BONDS.has(id) ? Math.round(layerNum) : null;
      const name = plainSklandText(bondsMap[id]?.name) || args.localBondNames?.get(id) || id;
      bonds.push({ id, name, layer, active });
      if (active && layer != null && layer > bestBondLayer) {
        bestBondLayer = layer;
        bestBondName = name;
      }
    }
    bonds.sort((a, b) => Number(b.active) - Number(a.active) || (b.layer ?? -1) - (a.layer ?? -1));
    const topBond = bonds.find((b) => b.active && b.layer != null) || bonds.find((b) => b.active) || null;
    const { date, ts } = formatDateCn(raw.gameEndTs ?? raw.gameStartTs);
    normalized.push({
      id: String(raw.id ?? ''),
      date,
      ts,
      modeCode,
      startTs: formatDateCn(raw.gameStartTs).ts,
      endTs: formatDateCn(raw.gameEndTs).ts,
      coinCost: raw.coinCost != null && Number.isSafeInteger(Number(raw.coinCost)) && Number(raw.coinCost)>=0 ? Number(raw.coinCost) : undefined,
      modeLabel,
      difficultyLabel,
      success,
      passRound: Number.isFinite(Number(raw.passRound)) ? Number(raw.passRound) : 0,
      strategyId,
      initiator:plainSklandText(strategies[strategyId]?.initiatorName),
      strategyName,
      bonds: bonds.filter((b) => b.active),
      topBondName: topBond?.name || '',
      topBondLayer: topBond?.layer ?? null,
      ...bossKills(raw.acBossInfo),
    });
  }

  normalized.sort((a, b) => b.ts - a.ts);
  const totalGames = normalized.length;
  const winRate = totalGames > 0 ? Math.round((wins / totalGames) * 100) : 0;

  let career: SklandCareerSummary | null = null;
  const decoded = decodeSklandCareer(args.careerRaw);
  if (decoded) {
    const badges = Array.isArray(decoded.bandBadges) ? decoded.bandBadges : [];
    const platedCount = badges.filter((b: any) => b?.masterVictor === true || Number(b?.masterVictor) === 1).length;
    const rawTitles = [
      ...(Array.isArray(decoded.normalTitles) ? decoded.normalTitles : []),
      ...(Array.isArray(decoded.specialTitles) ? decoded.specialTitles : []),
    ];
    const topTitles = rawTitles
      .map((t: any) => ({
        name: plainSklandText(t?.name),
        count: Number.isFinite(Number(t?.count)) ? Number(t.count) : null,
      }))
      .filter((t) => Boolean(t.name))
      .sort((a, b) => (b.count ?? 0) - (a.count ?? 0))
      .slice(0, 4);
    const user = decodeSklandRoot(args.careerRaw)?.gameUserInfo;
    const num = (v: unknown) => (Number.isFinite(Number(v)) ? Number(v) : undefined);
    career = {
      playerName: typeof user?.name === 'string' ? user.name : undefined,
      playerLevel: num(user?.level),
      avatarUrl: typeof user?.avatar?.url === 'string' ? user.avatar.url : undefined,
      maxMode: typeof decoded.mode === 'string' ? plainSklandText(decoded.mode) : undefined,
      totalTrophy: num(decoded.totalTrophyCnt),
      totalBeLike: num(decoded.totalBeLikeCnt),
      platedCount,
      totalBadges: badges.length,
      topTitles,
    };
  }

  return {
    fetchedAt: new Date().toISOString(),
    uid: args.uid,
    nickName: args.nickName || '博士',
    seasonId: args.seasonId,
    seasonName,
    totalGames,
    wins,
    winRate,
    bestBondName,
    bestBondLayer,
    recent: normalized,
    career,
  };
}

export class SklandClient {
  private readonly authPath: string;
  private readonly cachePath: string;
  private token = '';
  private tokenExpireAt = 0;
  private serverTimestamp: number | null = null;

  constructor(
    private readonly userDataDir: string,
    private readonly store?: import('./career-db').CareerStore,
    careerDir = userDataDir,
  ) {
    this.authPath = path.join(userDataDir, 'skland-auth.json');
    // 凭证固定在用户配置目录，数据库不可用时的战绩缓存跟随本地数据目录。
    this.cachePath = path.join(careerDir, 'skland-garrison-cache.json');
  }

  private readAuth(): SklandAuthRecord | null {
    try {
      if (!fs.existsSync(this.authPath)) return null;
      const raw = JSON.parse(fs.readFileSync(this.authPath, 'utf8'));
      if (!raw || typeof raw.cred !== 'string' || !raw.cred.trim()) return null;
      return {
        cred: raw.cred.trim(),
        uid: typeof raw.uid === 'string' ? raw.uid.trim() : '',
        nickName: typeof raw.nickName === 'string' ? raw.nickName.trim() : '',
        channelMasterId: typeof raw.channelMasterId === 'string' ? raw.channelMasterId : '1',
        updatedAt: typeof raw.updatedAt === 'string' ? raw.updatedAt : '',
      };
    } catch {
      return null;
    }
  }

  private writeAuth(rec: SklandAuthRecord): void {
    fs.mkdirSync(this.userDataDir, { recursive: true });
    fs.writeFileSync(this.authPath, JSON.stringify(rec, null, 2) + '\n', 'utf8');
  }

  private readCache(uid: string): SklandGarrisonSummary | null {
    if (this.store) {
      try {
        return this.store.sklandHistory(uid);
      } catch {
        return null;
      }
    }
    try {
      if (!fs.existsSync(this.cachePath)) return null;
      return JSON.parse(fs.readFileSync(this.cachePath, 'utf8')) as SklandGarrisonSummary;
    } catch {
      return null;
    }
  }

  private writeCache(summary: SklandGarrisonSummary): SklandGarrisonSummary {
    if (this.store) {
      // 入库失败时仍返回本次结果，不影响当次展示。
      try {
        const added = this.store.saveSkland(summary);
        const all = this.store.sklandHistory(summary.uid, summary.seasonId);
        if (all) return { ...all, synced: summary.recent.length, added };
      } catch {
        /* fall through */
      }
      return { ...summary, synced: summary.recent.length };
    }
    try {
      fs.mkdirSync(path.dirname(this.cachePath), { recursive: true });
      fs.writeFileSync(this.cachePath, JSON.stringify(summary, null, 2) + '\n', 'utf8');
    } catch {
      /* ignore cache write failure */
    }
    return summary;
  }

  getStatus(): SklandStatus {
    const auth = this.readAuth();
    const cached = auth?.cred && auth.uid ? this.readCache(auth.uid) : null;
    return {
      configured: Boolean(auth?.cred),
      uid: auth?.uid || '',
      nickName: auth?.nickName || '',
      updatedAt: auth?.updatedAt || '',
      cached: cached && auth && cached.uid===auth.uid && Array.isArray(cached.recent) ? cached : null,
    };
  }

  clearAuth(): SklandStatus {
    this.token = '';
    this.tokenExpireAt = 0;
    try { if (fs.existsSync(this.authPath)) fs.unlinkSync(this.authPath); } catch { /* ignore */ }
    // 已入库的历史战绩保留：接口只回溯最近 100 局，删掉就再也找不回来。重新绑定同一角色后照常显示。
    try { if (fs.existsSync(this.cachePath)) fs.unlinkSync(this.cachePath); } catch { /* ignore */ }
    return this.getStatus();
  }

  private async requestJson(
    type: SklandEndpointType,
    cred: string,
    params: Record<string, string | number | undefined | null> = {},
    uid = '',
    extraHeaders: Record<string, string> = {},
    retryAuth = true,
  ): Promise<any> {
    if (type !== 'refresh' && (!this.token || Date.now() >= this.tokenExpireAt)) {
      await this.refreshToken(cred);
    }
    const ep = buildSklandEndpoint(type, params, uid);
    const ts = this.serverTimestamp || Math.floor(Date.now() / 1000);
    const signObj = generateSklandSign(type === 'refresh' ? '' : this.token, ep.pathname, ep.query, ts);
    const headers: Record<string, string> = {
      'User-Agent': `Skland/${DEFAULT_SKLAND_PROFILE.apiVersion} (com.hypergryph.skland; build:${DEFAULT_SKLAND_PROFILE.build}; Android; )`,
      'Accept-Encoding': 'gzip',
      'Content-Type': 'application/json',
      'Accept-Language': 'zh-Hans-CN;q=1.0',
      platform: String(DEFAULT_SKLAND_PROFILE.platform),
      dId: DEFAULT_SKLAND_PROFILE.deviceId,
      vName: DEFAULT_SKLAND_PROFILE.signatureVersion,
      language: DEFAULT_SKLAND_PROFILE.language,
      sign: signObj.sign,
      timestamp: signObj.timestamp,
      cred,
      ...(type === 'refresh' ? {} : { token: this.token }),
      ...extraHeaders,
    };
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), 18000);
    let res: Response;
    try {
      res = await fetch(ep.url, { method: 'GET', headers, signal: controller.signal });
    } catch (e: any) {
      throw new Error(`连接森空岛接口超时或失败：${e?.message || String(e)}`);
    } finally {
      clearTimeout(timer);
    }

    let json: any = null;
    try { json = await res.json(); } catch { json = null; }
    if (!res.ok) {
      const code = Number(json?.code);
      if (retryAuth && type !== 'refresh' && (res.status === 401 || (res.status === 403 && [10002, 10003, 10004, 10005].includes(code)))) {
        await this.refreshToken(cred);
        return this.requestJson(type, cred, params, uid, extraHeaders, false);
      }
      throw new Error(`森空岛接口返回 ${res.status}${json?.message ? `：${json.message}` : ''}`);
    }
    if (!json || Number(json.code) !== 0) {
      throw new Error(json?.message ? `森空岛鉴权/查询失败：${json.message}` : `森空岛返回异常（code=${json?.code ?? 'empty'}）`);
    }
    return json;
  }

  private async refreshToken(cred: string): Promise<string> {
    const res = await this.requestJson('refresh', cred, {}, '', {}, false);
    const token = String(res?.data?.token || '');
    if (!token) throw new Error('森空岛 cred 无效或已过期，未能获取 API Token');
    this.token = token;
    const rawTs = Number(res?.timestamp);
    this.serverTimestamp = Number.isFinite(rawTs) && rawTs > 0 ? rawTs : Math.floor(Date.now() / 1000);
    const expiresIn = Number(res?.data?.expiresIn || res?.data?.expireIn || 300);
    this.tokenExpireAt = Date.now() + Math.max(30, Math.min(expiresIn - 15, 3600)) * 1000;
    return token;
  }

  private async resolveArknightsBinding(cred: string, preferredUid = ''): Promise<{ uid: string; nickName: string; channelMasterId: string }> {
    const res = await this.requestJson('binding', cred);
    const list: any[] = Array.isArray(res?.data?.list) ? res.data.list : [];
    const akApp = list.find((item) => item?.appCode === 'arknights') || list[0];
    const bindings: any[] = Array.isArray(akApp?.bindingList) ? akApp.bindingList : [];
    if (!bindings.length) {
      if (preferredUid) return { uid: preferredUid, nickName: '博士', channelMasterId: '1' };
      throw new Error('该森空岛账号下未找到绑定的明日方舟角色');
    }
    if (preferredUid && !bindings.some(b=>String(b.uid)===preferredUid)) throw new Error('绑定列表里找不到指定 UID');
    const chosen = (preferredUid ? bindings.find((b) => String(b?.uid) === preferredUid) : null)
      || bindings.find((b) => b?.isDefault)
      || bindings[0];
    return {
      uid: String(chosen.uid || preferredUid),
      nickName: String(chosen.nickName || '博士'),
      channelMasterId: String(chosen.channelMasterId || '1'),
    };
  }

  async saveAuth(credRaw: string, uidRaw = ''): Promise<SklandStatus> {
    const cred = String(credRaw || '').trim();
    const uidInput = String(uidRaw || '').trim();
    if (!cred) throw new Error('请粘贴森空岛 cred 凭证');
    this.token = '';
    this.tokenExpireAt = 0;
    const binding = await this.resolveArknightsBinding(cred, uidInput);
    this.writeAuth({
      cred,
      uid: binding.uid,
      nickName: binding.nickName,
      channelMasterId: binding.channelMasterId,
      updatedAt: new Date().toISOString(),
    });
    return this.getStatus();
  }

  async fetchGarrisonSummary(seasonId = '', localBondNames?: Map<string, string>): Promise<SklandGarrisonSummary> {
    const auth = this.readAuth();
    if (!auth?.cred) throw new Error('尚未配置森空岛凭证，请先填写 cred 或改用粘贴截图');

    let uid = auth.uid;
    let nickName = auth.nickName;
    let channelMasterId = auth.channelMasterId || '1';
    if (!uid) {
      const b = await this.resolveArknightsBinding(auth.cred);
      uid = b.uid;
      nickName = b.nickName;
      channelMasterId = b.channelMasterId;
      this.writeAuth({ ...auth, uid, nickName, channelMasterId, updatedAt: new Date().toISOString() });
    }

    const roleHeaders = { 'sk-game-role': `1_${uid}_${channelMasterId === '2' ? '2' : '0'}` };
    const resResource = await this.requestJson('garrison_resource', auth.cred, { seasonId }, uid, roleHeaders);
    const resource = resResource?.data || {};
    const selectedSeason = seasonId || String(resource?.versionInfo?.seasonId || 'act3autochess');

    const resHistory = await this.requestJson('garrison_history', auth.cred, { seasonId: selectedSeason }, uid, roleHeaders);
    const rawRecords: any[] = Array.isArray(resHistory?.data?.records) ? resHistory.data.records : [];
    const filtered = rawRecords.filter((r) => !selectedSeason || String(r?.activityId || selectedSeason) === selectedSeason);

    let careerRaw: any = null;
    try {
      const resCareer = await this.requestJson(
        'garrison_career',
        auth.cred,
        { seasonId: selectedSeason },
        uid,
        { 'x-transformed': 'base64' },
      );
      careerRaw = resCareer?.data || null;
    } catch {
      /* 履历为附加数据，失败不影响主战绩展示 */
    }

    const summary = normalizeSklandSummary({
      uid,
      nickName,
      seasonId: selectedSeason,
      records: filtered,
      resource,
      careerRaw,
      localBondNames,
    });
    if (this.readAuth()?.uid !== uid) throw new Error('角色已更改，请重新同步');
    return this.writeCache(summary);
  }
}
