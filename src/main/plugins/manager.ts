/**
 * 插件注册中心与生命周期管理器（PluginManager）。
 *
 * 职责：
 * - 扫描 `%APPDATA%\arknights-live\plugins\<plugin-id>\`（零插件时零额外开销、不创建多余文件）；
 * - 严格隔离损坏/非法/越权插件，单个插件报错不影响其他插件或主程序启动；
 * - 持久化 `plugins/registry.json`（原子写入）；
 * - 当已启用的主题或语音包在重载后失效/缺失时自动安全回退默认，并给出可读提示；
 * - 通过 onChange 回调驱动 Studio / Overlay / SideRail 三窗实时热同步。
 */
import * as crypto from 'node:crypto';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { importPluginFromFolder, importPluginFromZip } from './importer';
import type { PluginAssetResolver, PluginAssetScope } from './protocol';
import {
  ALLOWED_AUDIO_MIME,
  ALLOWED_IMAGE_MIME,
  MAX_README_BYTES,
  MAX_SCANNED_PLUGINS,
  isStrictlyInsideDir,
  isValidPluginId,
  resolveSafePluginFile,
} from './security';
import {
  ActiveThemePayload,
  ActiveVoicePayload,
  COMPUTE_KINDS,
  ComputePluginKind,
  DEFAULT_PLUGIN_AUDIO_SETTINGS,
  PluginActionResult,
  PluginAudioSettings,
  PluginImportResult,
  PluginReadmeResult,
  PluginRecord,
  PluginRegistryState,
  PluginRuntimeSnapshot,
} from './types';
import { ValidatedPluginEntry, validatePluginDirectory } from './validator';

export interface PluginManagerOptions {
  pluginsDir: string;
  currentAppVersion: string;
  onChange?: (snapshot: PluginRuntimeSnapshot) => void;
  onLog?: (level: 'info' | 'warn' | 'error', msg: string, meta?: Record<string, unknown>) => void;
}

const REGISTRY_FILE = 'registry.json';

function clampVolume(v: unknown, fallback = DEFAULT_PLUGIN_AUDIO_SETTINGS.volume): number {
  if (typeof v !== 'number' || !Number.isFinite(v)) return fallback;
  return Math.round(Math.max(0, Math.min(1, v)) * 100) / 100;
}

function defaultRegistryState(): PluginRegistryState {
  return {
    schemaVersion: 1,
    compute: {},
    activeThemeId: null,
    activeVoiceId: null,
    audio: { ...DEFAULT_PLUGIN_AUDIO_SETTINGS },
    updatedAt: new Date(0).toISOString(),
  };
}

function normalizeRegistryState(raw: unknown): PluginRegistryState {
  const base = defaultRegistryState();
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return base;
  const obj = raw as Record<string, unknown>;
  const compute = base.compute;
  for (const kind of COMPUTE_KINDS) {
    const selection = (obj.compute as PluginRegistryState['compute'] | undefined)?.[kind];
    if (selection && isValidPluginId(selection.id) && typeof selection.digest === 'string' && /^[a-f0-9]{64}$/.test(selection.digest)) {
      compute[kind] = { id: selection.id, digest: selection.digest };
    }
  }
  const activeThemeId = isValidPluginId(obj.activeThemeId) ? obj.activeThemeId : null;
  const activeVoiceId = isValidPluginId(obj.activeVoiceId) ? obj.activeVoiceId : null;
  const rawAudio = obj.audio && typeof obj.audio === 'object' && !Array.isArray(obj.audio)
    ? (obj.audio as Record<string, unknown>)
    : {};
  const audio: PluginAudioSettings = {
    muted: typeof rawAudio.muted === 'boolean' ? rawAudio.muted : base.audio.muted,
    volume: clampVolume(rawAudio.volume, base.audio.volume),
  };
  return {
    schemaVersion: 1,
    compute,
    activeThemeId,
    activeVoiceId,
    audio,
    updatedAt: typeof obj.updatedAt === 'string' ? obj.updatedAt : base.updatedAt,
  };
}

export class PluginManager implements PluginAssetResolver {
  private readonly pluginsDir: string;
  private readonly registryPath: string;
  private registry: PluginRegistryState = defaultRegistryState();
  private entries = new Map<string, ValidatedPluginEntry>();
  private records: PluginRecord[] = [];
  private activeTheme: ActiveThemePayload | null = null;
  private activeVoice: ActiveVoicePayload | null = null;
  private fallbackNotice: string | null = null;
  private revision = 0;
  private computeGeneration = { 'sim-backend': 0, 'formation-proposer': 0 };
  private computeNotices: PluginRuntimeSnapshot['computeNotices'] = {};
  private themeRevision = 0;
  private voiceRevision = 0;
  private lastThemeSig = '';
  private lastVoiceSig = '';
  private saveSeq = 0;
  private saveTimer: NodeJS.Timeout | null = null;
  private saveDirty = false;

  constructor(private readonly opts: PluginManagerOptions) {
    this.pluginsDir = path.resolve(opts.pluginsDir);
    this.registryPath = path.join(this.pluginsDir, REGISTRY_FILE);
    this.loadRegistry();
    this.reload({ silent: true });
  }

  getPluginsDir(): string {
    return this.pluginsDir;
  }

  ensurePluginsDir(): string {
    fs.mkdirSync(this.pluginsDir, { recursive: true });
    return this.pluginsDir;
  }

  /** 按已扫描记录解析单个插件目录（严格校验位于 pluginsDir 内且非符号链接，防止任意路径打开）。 */
  resolveInstalledPluginDir(pluginKey: string): string | null {
    if (typeof pluginKey !== 'string' || !pluginKey.trim()) return null;
    const key = pluginKey.trim();
    const rec = this.records.find((r) => r.id === key || r.dirName === key);
    if (!rec || !rec.dirName) return null;
    const candidate = path.join(this.pluginsDir, rec.dirName);
    if (!isStrictlyInsideDir(this.pluginsDir, candidate)) return null;
    try {
      const lst = fs.lstatSync(candidate);
      if (lst.isSymbolicLink() || !lst.isDirectory()) return null;
      const rootReal = fs.realpathSync(this.pluginsDir);
      const real = fs.realpathSync(candidate);
      if (!isStrictlyInsideDir(rootReal, real)) return null;
      return real;
    } catch {
      return null;
    }
  }

  /** 安全读取已安装插件目录根部 README.md（防穿越/符号链接/超大文件，前端仅安全纯文本结构渲染）。 */
  readPluginReadme(pluginKey: string): PluginReadmeResult {
    const dir = this.resolveInstalledPluginDir(pluginKey);
    if (!dir) {
      return { ok: false, content: null, error: '未找到对应的已安装插件目录' };
    }
    let matchedName: string | null = null;
    try {
      const entries = fs.readdirSync(dir, { withFileTypes: true });
      const found = entries.find((e) => !e.isDirectory() && e.name.toLowerCase() === 'readme.md');
      if (found) matchedName = found.name;
    } catch {
      return { ok: false, content: null, error: '无法读取插件目录内容' };
    }
    if (!matchedName) {
      return { ok: true, content: null };
    }
    const safe = resolveSafePluginFile(dir, matchedName, {
      allowedExtensions: ['.md'],
      maxBytes: MAX_README_BYTES,
    });
    if (!safe.ok) {
      return { ok: false, content: null, error: safe.error };
    }
    let fd = -1;
    try {
      fd = fs.openSync(safe.realPath, 'r');
      const st = fs.fstatSync(fd);
      if (!st.isFile()) {
        return { ok: false, content: null, error: '目标不是常规文件' };
      }
      if (st.size > MAX_README_BYTES) {
        return { ok: false, content: null, error: `文件体积超限 (${st.size} > ${MAX_README_BYTES} 字节): ${matchedName}` };
      }
      const buf = Buffer.allocUnsafe(MAX_README_BYTES + 1);
      let total = 0;
      while (total < buf.length) {
        const n = fs.readSync(fd, buf, total, buf.length - total, total);
        if (n <= 0) break;
        total += n;
      }
      if (total > MAX_README_BYTES) {
        return { ok: false, content: null, error: `文件体积超限 (> ${MAX_README_BYTES} 字节): ${matchedName}` };
      }
      const content = buf.subarray(0, total).toString('utf8').replace(/^\uFEFF/, '');
      return { ok: true, content, fileName: matchedName };
    } catch {
      return { ok: false, content: null, error: '读取 README.md 失败' };
    } finally {
      if (fd >= 0) {
        try {
          fs.closeSync(fd);
        } catch {
          /* ignore */
        }
      }
    }
  }

  hasActiveVoicePack(): boolean {
    return this.activeVoice !== null;
  }

  hasActiveTheme(): boolean {
    return this.activeTheme !== null;
  }

  getActiveTheme(): ActiveThemePayload | null {
    return this.activeTheme ? { ...this.activeTheme, warnings: [...this.activeTheme.warnings] } : null;
  }

  getActiveVoice(): ActiveVoicePayload | null {
    return this.activeVoice
      ? { ...this.activeVoice, triggers: this.activeVoice.triggers.map((t) => ({ ...t, clips: [...t.clips] })) }
      : null;
  }

  resolveActivePluginAssetScope(pluginId: string): PluginAssetScope | null {
    const entry = this.entries.get(pluginId);
    if (!entry || entry.record.status !== 'ready' || !entry.record.manifest) return null;
    if (entry.record.manifest.kind === 'theme' && this.registry.activeThemeId === pluginId) {
      return { pluginDir: entry.pluginDir, allowedMime: ALLOWED_IMAGE_MIME };
    }
    if (entry.record.manifest.kind === 'voice' && this.registry.activeVoiceId === pluginId) {
      return { pluginDir: entry.pluginDir, allowedMime: ALLOWED_AUDIO_MIME };
    }
    return null;
  }

  getSnapshot(): PluginRuntimeSnapshot {
    return {
      pluginsDir: this.pluginsDir,
      plugins: this.records.map((r) => ({
        ...r,
        errors: [...r.errors],
        warnings: [...r.warnings],
        manifest: r.manifest ? { ...r.manifest, permissions: [...r.manifest.permissions] } : null,
        stats: r.stats ? { ...r.stats } : undefined,
      })),
      activeThemeId: this.registry.activeThemeId,
      activeVoiceId: this.registry.activeVoiceId,
      activeTheme: this.getActiveTheme(),
      activeVoice: this.getActiveVoice(),
      audio: { ...this.registry.audio },
      fallbackNotice: this.fallbackNotice,
      computeNotices: { ...this.computeNotices },
      revision: this.revision,
    };
  }

  private log(level: 'info' | 'warn' | 'error', msg: string, meta?: Record<string, unknown>): void {
    this.opts.onLog?.(level, msg, meta);
  }

  private loadRegistry(): void {
    try {
      if (!fs.existsSync(this.registryPath)) {
        this.registry = defaultRegistryState();
        return;
      }
      const stat = fs.lstatSync(this.registryPath);
      if (stat.isSymbolicLink() || !stat.isFile() || stat.size > 64 * 1024) {
        this.log('warn', 'invalid registry.json ignored', { path: this.registryPath });
        this.registry = defaultRegistryState();
        return;
      }
      const parsed = JSON.parse(fs.readFileSync(this.registryPath, 'utf8'));
      this.registry = normalizeRegistryState(parsed);
    } catch (err) {
      this.log('warn', 'failed to load registry.json, resetting defaults', {
        error: err instanceof Error ? err.message : String(err),
      });
      this.registry = defaultRegistryState();
    }
  }

  private saveRegistry(): boolean {
    if (this.saveTimer) {
      clearTimeout(this.saveTimer);
      this.saveTimer = null;
    }
    this.saveDirty = false;
    this.registry.updatedAt = new Date().toISOString();
    const suffix = `${process.pid}.${Date.now()}.${++this.saveSeq}.${crypto.randomBytes(4).toString('hex')}`;
    const tmpPath = `${this.registryPath}.${suffix}.tmp`;
    const content = JSON.stringify(this.registry, null, 2) + '\n';
    try {
      fs.mkdirSync(this.pluginsDir, { recursive: true });
      fs.writeFileSync(tmpPath, content, 'utf8');
      fs.renameSync(tmpPath, this.registryPath);
      return true;
    } catch (err) {
      try {
        if (fs.existsSync(tmpPath)) fs.rmSync(tmpPath, { force: true });
      } catch {
        /* ignore */
      }
      this.log('error', 'failed to save registry.json', {
        error: err instanceof Error ? err.message : String(err),
      });
      return false;
    }
  }

  private scheduleRegistrySave(): void {
    this.saveDirty = true;
    if (this.saveTimer) clearTimeout(this.saveTimer);
    this.saveTimer = setTimeout(() => {
      this.saveTimer = null;
      this.flushRegistrySave();
    }, 250);
    this.saveTimer.unref?.();
  }

  flushRegistrySave(): void {
    if (this.saveTimer) {
      clearTimeout(this.saveTimer);
      this.saveTimer = null;
    }
    if (!this.saveDirty) return;
    this.saveRegistry();
  }

  private emitChange(): void {
    this.opts.onChange?.(this.getSnapshot());
  }

  reload(opts: { silent?: boolean; refreshCompute?: boolean } = {}): PluginRuntimeSnapshot {
    this.revision += 1;
    this.entries.clear();
    this.records = [];

    const fallbackMessages: string[] = [];
    let registryDirty = false;

    if (fs.existsSync(this.pluginsDir)) {
      let dirEntries: fs.Dirent[] = [];
      try {
        dirEntries = fs.readdirSync(this.pluginsDir, { withFileTypes: true });
      } catch (err) {
        this.log('error', 'failed to read plugins directory', {
          pluginsDir: this.pluginsDir,
          error: err instanceof Error ? err.message : String(err),
        });
      }

      const folderNames = dirEntries
        .filter((d) => !d.name.startsWith('.') && d.name !== REGISTRY_FILE)
        .filter((d) => d.isDirectory() || d.isSymbolicLink())
        .map((d) => d.name)
        .sort((a, b) => a.localeCompare(b));

      let selectedFolders = folderNames;
      if (folderNames.length > MAX_SCANNED_PLUGINS) {
        this.log('warn', 'plugin directory count exceeds scan cap', {
          total: folderNames.length,
          cap: MAX_SCANNED_PLUGINS,
        });
        // 确保当前已启用插件优先被纳入扫描，避免被排序截断误触发回退
        const pinned = new Set<string>(
          [this.registry.activeThemeId, this.registry.activeVoiceId, ...COMPUTE_KINDS.map(k => this.registry.compute[k]?.id)].filter(
            (id): id is string => Boolean(id && folderNames.includes(id)),
          ),
        );
        selectedFolders = [
          ...pinned,
          ...folderNames.filter((n) => !pinned.has(n)).slice(0, Math.max(0, MAX_SCANNED_PLUGINS - pinned.size)),
        ].sort((a, b) => a.localeCompare(b));
      }

      for (const dirName of selectedFolders) {
        const pluginDir = path.join(this.pluginsDir, dirName);
        try {
          const validated = validatePluginDirectory(pluginDir, {
            requireDirNameMatchId: true,
            currentAppVersion: this.opts.currentAppVersion,
          });
          if (validated.record.status === 'ready') {
            this.entries.set(validated.record.id, validated);
          }
          this.records.push(validated.record);
        } catch (err) {
          this.records.push({
            id: dirName,
            dirName,
            status: 'error',
            enabled: false,
            manifest: null,
            errors: [`插件扫描异常已隔离: ${err instanceof Error ? err.message : String(err)}`],
            warnings: [],
          });
        }
      }
    }

    // 校验已激活主题包；仅当主题内容或启用对象真正变化时递增 themeRevision，避免无关重载打断样式
    this.activeTheme = null;
    let nextThemeSig = '';
    if (this.registry.activeThemeId) {
      const targetId = this.registry.activeThemeId;
      const hit = this.entries.get(targetId);
      if (hit && hit.record.status === 'ready' && hit.record.manifest?.kind === 'theme' && hit.themePayload) {
        nextThemeSig = `${hit.themePayload.pluginId}@${hit.themePayload.version}:${crypto.createHash('sha256').update(hit.themePayload.css).digest('hex').slice(0, 12)}`;
        if (nextThemeSig !== this.lastThemeSig) {
          this.themeRevision += 1;
          this.lastThemeSig = nextThemeSig;
        }
        this.activeTheme = { ...hit.themePayload, revision: this.themeRevision };
        hit.record.enabled = true;
      } else {
        const broken = this.records.find((r) => r.id === targetId || r.dirName === targetId);
        const reason = broken?.errors[0] || broken?.warnings[0] || '插件目录缺失或已被移除';
        fallbackMessages.push(`主题包 "${targetId}" 加载失败（${reason}），已自动回退默认主题`);
        this.registry.activeThemeId = null;
        registryDirty = true;
      }
    }
    if (!nextThemeSig && this.lastThemeSig !== '') {
      this.themeRevision += 1;
      this.lastThemeSig = '';
    }

    // 校验已激活语音包；独立维护 voiceRevision，防止切换主题时误打断正在播放的语音与冷却状态
    this.activeVoice = null;
    let nextVoiceSig = '';
    if (this.registry.activeVoiceId) {
      const targetId = this.registry.activeVoiceId;
      const hit = this.entries.get(targetId);
      if (hit && hit.record.status === 'ready' && hit.record.manifest?.kind === 'voice' && hit.voicePayload) {
        nextVoiceSig = `${hit.voicePayload.pluginId}@${hit.voicePayload.version}:${crypto.createHash('sha256').update(JSON.stringify(hit.voicePayload)).digest('hex').slice(0, 12)}`;
        if (nextVoiceSig !== this.lastVoiceSig) {
          this.voiceRevision += 1;
          this.lastVoiceSig = nextVoiceSig;
        }
        this.activeVoice = { ...hit.voicePayload, revision: this.voiceRevision };
        hit.record.enabled = true;
      } else {
        const broken = this.records.find((r) => r.id === targetId || r.dirName === targetId);
        const reason = broken?.errors[0] || broken?.warnings[0] || '插件目录缺失或已被移除';
        fallbackMessages.push(`语音包 "${targetId}" 加载失败（${reason}），已自动停用`);
        this.registry.activeVoiceId = null;
        registryDirty = true;
      }
    }
    if (!nextVoiceSig && this.lastVoiceSig !== '') {
      this.voiceRevision += 1;
      this.lastVoiceSig = '';
    }

    for (const kind of COMPUTE_KINDS) {
      const selection = this.registry.compute[kind];
      if (!selection) continue;
      const hit = this.entries.get(selection.id);
      const valid = hit?.record.manifest?.kind === kind && hit.compute?.digest === selection.digest;
      if (opts.refreshCompute !== false || !valid) {
        this.computeGeneration[kind]++;
        delete this.computeNotices[kind];
      }
      if (valid) {
        hit.record.enabled = true;
      } else {
        delete this.registry.compute[kind];
        fallbackMessages.push(`计算插件 "${selection.id}" 已变更或不可用，已停用。请检查后重新授权`);
        registryDirty = true;
      }
    }

    this.fallbackNotice = fallbackMessages.length > 0 ? fallbackMessages.join('；') : null;
    if (registryDirty) {
      this.saveRegistry();
    }
    if (this.fallbackNotice) {
      this.log('warn', 'plugin auto-fallback triggered', { notice: this.fallbackNotice });
    }
    if (!opts.silent) {
      this.emitChange();
    }
    return this.getSnapshot();
  }

  setComputeNotice(kind: ComputePluginKind, reason: string | null): void {
    if ((this.computeNotices[kind] ?? null) === reason) return;
    if (reason) this.computeNotices[kind] = reason;
    else delete this.computeNotices[kind];
    this.revision++;
    this.emitChange();
  }

  /** 不向渲染进程传递可执行路径。每次实际启动前复核授权、内容与文件位置。 */
  getCompute(kind: ComputePluginKind) {
    const selection = this.registry.compute[kind];
    if (!selection) return null;
    const manifest = this.entries.get(selection.id)?.record.manifest;
    if (manifest?.kind !== kind) return null;
    const generation = this.computeGeneration[kind];
    return {
      id: selection.id,
      key: `${selection.id}@${generation}:${selection.digest}`,
      gameVersions: manifest.compat?.gameVersions?.slice(),
      resolveEntry: () => {
        if (generation !== this.computeGeneration[kind] || selection !== this.registry.compute[kind])
          throw new Error('计算插件授权已失效');
        const check = validatePluginDirectory(path.join(this.pluginsDir, selection.id), {
          requireDirNameMatchId: true, currentAppVersion: this.opts.currentAppVersion,
        });
        if (check.record.manifest?.kind !== kind || check.compute?.digest !== selection.digest)
          throw new Error('计算插件已变更，请重载后重新授权');
        return check.compute.entry;
      },
    };
  }

  async setActiveCompute(kind: ComputePluginKind, id: string | null,
    confirm: (digest: string) => Promise<boolean>): Promise<PluginActionResult> {
    const fail = (error: string) => ({ ok: false, error, snapshot: this.getSnapshot() });
    if (!COMPUTE_KINDS.includes(kind)) return fail('未知计算插件类型');
    const previous = this.registry.compute[kind];
    if (id === null) {
      delete this.registry.compute[kind];
    } else {
      const hit = this.entries.get(id);
      if (!hit?.compute || hit.record.manifest?.kind !== kind) return fail('未找到可用计算插件');
      const { digest } = hit.compute;
      if (!await confirm(digest)) return fail('未授权运行计算插件');
      if (this.entries.get(id) !== hit || this.registry.compute[kind] !== previous)
        return fail('插件列表已更新，请重新选择');
      this.registry.compute[kind] = { id, digest };
    }
    const saved = this.saveRegistry();
    if (!saved && id !== null) {
      if (previous) this.registry.compute[kind] = previous;
      else delete this.registry.compute[kind];
      return fail('无法保存授权，未启用计算插件');
    }
    this.computeGeneration[kind]++;
    delete this.computeNotices[kind];
    // 对话框打开期间磁盘可能发生变化，重新扫描并核对刚才确认的指纹。
    const snapshot = this.reload({ refreshCompute: false });
    if (!saved) return fail('本次已停用，但无法保存设置。重启前请移除该插件');
    if (id !== null && !this.registry.compute[kind]) return fail('插件已变更，未启动');
    return { ok: true, snapshot };
  }

  setActiveTheme(pluginId: string | null): PluginActionResult {
    if (pluginId === null || pluginId === '') {
      this.registry.activeThemeId = null;
      this.fallbackNotice = null;
      this.saveRegistry();
      return { ok: true, snapshot: this.reload({ refreshCompute: false }) };
    }

    if (!isValidPluginId(pluginId)) {
      return { ok: false, error: `非法主题插件 ID: ${String(pluginId)}`, snapshot: this.getSnapshot() };
    }

    const hit = this.entries.get(pluginId);
    if (!hit || hit.record.status !== 'ready' || hit.record.manifest?.kind !== 'theme' || !hit.themePayload) {
      const broken = this.records.find((r) => r.id === pluginId || r.dirName === pluginId);
      const reason = broken?.errors[0] || broken?.warnings[0] || '未找到可用主题包';
      return {
        ok: false,
        error: `无法启用主题包 "${pluginId}": ${reason}`,
        snapshot: this.getSnapshot(),
      };
    }

    // 启用前实时复验磁盘文件，防止扫描后被篡改
    const rechecked = validatePluginDirectory(hit.pluginDir, {
      requireDirNameMatchId: true,
      currentAppVersion: this.opts.currentAppVersion,
    });
    if (rechecked.record.status !== 'ready' || !rechecked.themePayload) {
      const reason = rechecked.record.errors[0] || rechecked.record.warnings[0] || '主题包复验失败';
      const wasActive = this.registry.activeThemeId === pluginId;
      if (wasActive) {
        this.registry.activeThemeId = null;
        this.saveRegistry();
      }
      this.reload({ silent: true, refreshCompute: false });
      this.fallbackNotice = wasActive
        ? `主题包 "${pluginId}" 校验失败（${reason}），已自动回退默认主题`
        : `主题包 "${pluginId}" 启用失败（${reason}），已保持当前主题不变`;
      this.emitChange();
      return { ok: false, error: this.fallbackNotice, snapshot: this.getSnapshot() };
    }

    this.registry.activeThemeId = pluginId;
    this.fallbackNotice = null;
    this.saveRegistry();
    return { ok: true, snapshot: this.reload({ refreshCompute: false }) };
  }

  setActiveVoice(pluginId: string | null): PluginActionResult {
    if (pluginId === null || pluginId === '') {
      this.registry.activeVoiceId = null;
      this.fallbackNotice = null;
      this.saveRegistry();
      return { ok: true, snapshot: this.reload({ refreshCompute: false }) };
    }

    if (!isValidPluginId(pluginId)) {
      return { ok: false, error: `非法语音插件 ID: ${String(pluginId)}`, snapshot: this.getSnapshot() };
    }

    const hit = this.entries.get(pluginId);
    if (!hit || hit.record.status !== 'ready' || hit.record.manifest?.kind !== 'voice' || !hit.voicePayload) {
      const broken = this.records.find((r) => r.id === pluginId || r.dirName === pluginId);
      const reason = broken?.errors[0] || broken?.warnings[0] || '未找到可用语音包';
      return {
        ok: false,
        error: `无法启用语音包 "${pluginId}": ${reason}`,
        snapshot: this.getSnapshot(),
      };
    }

    const rechecked = validatePluginDirectory(hit.pluginDir, {
      requireDirNameMatchId: true,
      currentAppVersion: this.opts.currentAppVersion,
    });
    if (rechecked.record.status !== 'ready' || !rechecked.voicePayload) {
      const reason = rechecked.record.errors[0] || rechecked.record.warnings[0] || '语音包复验失败';
      const wasActive = this.registry.activeVoiceId === pluginId;
      if (wasActive) {
        this.registry.activeVoiceId = null;
        this.saveRegistry();
      }
      this.reload({ silent: true, refreshCompute: false });
      this.fallbackNotice = wasActive
        ? `语音包 "${pluginId}" 校验失败（${reason}），已自动停用`
        : `语音包 "${pluginId}" 启用失败（${reason}），已保持当前设置不变`;
      this.emitChange();
      return { ok: false, error: this.fallbackNotice, snapshot: this.getSnapshot() };
    }

    this.registry.activeVoiceId = pluginId;
    this.fallbackNotice = null;
    this.saveRegistry();
    return { ok: true, snapshot: this.reload({ refreshCompute: false }) };
  }

  setAudioSettings(patch: Partial<PluginAudioSettings>, opts?: { deferSave?: boolean }): PluginRuntimeSnapshot {
    if (typeof patch.muted === 'boolean') {
      this.registry.audio.muted = patch.muted;
    }
    if (patch.volume !== undefined) {
      this.registry.audio.volume = clampVolume(patch.volume, this.registry.audio.volume);
    }
    if (opts?.deferSave) {
      this.scheduleRegistrySave();
    } else {
      this.saveRegistry();
    }
    this.revision += 1;
    const snap = this.getSnapshot();
    this.emitChange();
    return snap;
  }

  importFromFolder(folderPath: string, opts: { overwrite?: boolean } = {}): PluginImportResult {
    const res = importPluginFromFolder(folderPath, this.pluginsDir, {
      overwrite: opts.overwrite,
      currentAppVersion: this.opts.currentAppVersion,
    });
    if (!res.ok) {
      return {
        ok: false,
        error: res.error,
        ...(res.conflict ? { conflict: res.conflict } : {}),
        snapshot: this.getSnapshot(),
      };
    }
    const snapshot = this.reload({ refreshCompute: false });
    return {
      ok: true,
      pluginId: res.pluginId,
      name: res.name,
      snapshot,
    };
  }

  importFromZip(zipFilePath: string, opts: { overwrite?: boolean } = {}): PluginImportResult {
    const res = importPluginFromZip(zipFilePath, this.pluginsDir, {
      overwrite: opts.overwrite,
      currentAppVersion: this.opts.currentAppVersion,
    });
    if (!res.ok) {
      return {
        ok: false,
        error: res.error,
        ...(res.conflict ? { conflict: res.conflict } : {}),
        snapshot: this.getSnapshot(),
      };
    }
    const snapshot = this.reload({ refreshCompute: false });
    return {
      ok: true,
      pluginId: res.pluginId,
      name: res.name,
      snapshot,
    };
  }
}
