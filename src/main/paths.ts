/**
 * 统一解析开发态与打包态（resources/app + resources/assets + extraResources + userData）的路径。
 *
 * 约定：
 * - 核心代码与数据（dist / renderer / data）：位于 appRoot（打包后为 resources/app）
 * - 静态图片素材（assets）：开发态在仓库根目录；打包态独立置于 resources/assets（便于增量补丁更新）
 * - 外部进程需要直接执行的脚本与工具（scripts / bin）：
 *   开发态在 appRoot；打包态由 electron-builder 放到 process.resourcesPath
 * - 可写数据（records / exports / selftest）：
 *   打包态默认落入 app.getPath('userData')（可用 AK_DATA_DIR / AK_RECORDS_DIR 覆盖）；
 *   开发态 records/exports 保留在仓库根目录便于本地开发。
 * - 战斗推演核心引擎（vendor/stronghold-sim）：已内置精简无头子集（打包后在 process.resourcesPath/vendor/stronghold-sim），
 *   发行版只接受显式配置的外部引擎，避免加载桌面等目录下的无关仓库。
 */
import * as fs from 'node:fs';
import * as path from 'node:path';

export interface ResolveAppPathsInput {
  isPackaged: boolean;
  appRoot: string;
  resourcesPath?: string;
  userDataDir: string;
  exeDir?: string;
  env?: NodeJS.ProcessEnv;
  configuredSpRoot?: string;
  existsSync?: (p: string) => boolean;
}

export interface AppPaths {
  isPackaged: boolean;
  appRoot: string;
  runtimeRoot: string;
  assetsDir: string;
  dataDir: string;
  rendererDir: string;
  uiDir: string;
  scriptsDir: string;
  liveCaptureScript: string;
  watchWindowScript: string;
  simWorkerHostScript: string;
  capturerExe: string;
  winHelperExe: string;
  /** 站位求解器（AlphaArk 站位生成器 + 打分器，native/placement-solver 编译出的 sh_place.exe） */
  placementSolverExe: string;
  /** 站位求解器的数据与模型目录（含 data/ 与 models/） */
  placementSolverRoot: string;
  updaterExe: string;
  manifestFile: string;
  writableRoot: string;
  updatesDir: string;
  recordsDir: string;
  exportsDir: string;
  logsDir: string;
  selftestDir: string;
  pluginsDir: string;
  spRoot: string;
}

/**
 * 解析独立的用户插件目录（与 resources/app-manifest.json 增量更新彻底解耦）。
 * 优先级：AK_PLUGINS_DIR > userDataDir/plugins。
 * AK_DATA_DIR 与可迁移的对局数据不参与解析。
 */
export function getPluginsDir(userDataDir: string, env: NodeJS.ProcessEnv = process.env): string {
  const envPluginsDir = trimEnv(env, 'AK_PLUGINS_DIR');
  if (envPluginsDir) return path.resolve(envPluginsDir);
  return path.resolve(userDataDir, 'plugins');
}

function trimEnv(env: NodeJS.ProcessEnv, key: string): string {
  const v = env[key];
  return typeof v === 'string' ? v.trim() : '';
}

export function findStrongholdProtocolRoot(opts: {
  isPackaged?: boolean;
  appRoot: string;
  runtimeRoot?: string;
  userDataDir: string;
  exeDir?: string;
  env?: NodeJS.ProcessEnv;
  configuredSpRoot?: string;
  existsSync?: (p: string) => boolean;
}): string {
  const env = opts.env ?? process.env;
  const exists = opts.existsSync ?? fs.existsSync;
  const envSp = trimEnv(env, 'SP_ROOT');
  const candidates: string[] = [];
  const push = (p?: string): void => {
    if (!p) return;
    const resolved = path.resolve(p);
    if (!candidates.includes(resolved)) candidates.push(resolved);
  };

  // 1) 显式环境变量 / 用户配置
  push(envSp);
  push(opts.configuredSpRoot?.trim());
  // 2) 仅开发态自动查找相邻仓库。
  if (!opts.isPackaged) {
    if (opts.exeDir) {
      push(path.join(opts.exeDir, 'Stronghold-Protocol'));
      push(path.resolve(opts.exeDir, '..', 'Stronghold-Protocol'));
    }
    push(path.join(opts.userDataDir, 'Stronghold-Protocol'));
  }
  // 3) 内置精简核心引擎（打包态 resources/vendor/stronghold-sim；开发态 <repo>/vendor/stronghold-sim）
  if (opts.runtimeRoot) {
    push(path.join(opts.runtimeRoot, 'vendor', 'stronghold-sim'));
  }
  push(path.join(opts.appRoot, 'vendor', 'stronghold-sim'));
  // 4) 开发态外部同级仓库兜底
  if (!opts.isPackaged) {
    push(path.resolve(opts.appRoot, '..', 'Stronghold-Protocol'));
    push(path.resolve(opts.appRoot, '..', 'arknights', 'Stronghold-Protocol'));
  }

  for (const dir of candidates) {
    if (exists(path.join(dir, 'server', 'data.js'))) return dir;
  }
  return '';
}

export function resolveAppPaths(input: ResolveAppPathsInput): AppPaths {
  const env = input.env ?? process.env;
  const isPackaged = Boolean(input.isPackaged);
  const appRoot = path.resolve(input.appRoot);
  const userDataDir = path.resolve(input.userDataDir);
  const runtimeRoot = isPackaged && input.resourcesPath ? path.resolve(input.resourcesPath) : appRoot;

  const envDataDir = trimEnv(env, 'AK_DATA_DIR');
  const writableRoot = envDataDir ? path.resolve(envDataDir) : isPackaged ? userDataDir : appRoot;

  const envRecordsDir = trimEnv(env, 'AK_RECORDS_DIR');
  const recordsDir = envRecordsDir ? path.resolve(envRecordsDir) : path.join(writableRoot, 'records');
  const exportsDir = path.join(writableRoot, 'exports');
  const logsDir = path.join(writableRoot, 'logs');
  const updatesDir = path.join(envDataDir ? writableRoot : userDataDir, 'updates');
  const selftestDir = isPackaged ? path.join(userDataDir, 'selftest') : path.join(appRoot, 'shots', 'selftest');
  const pluginsDir = getPluginsDir(userDataDir, env);

  const scriptsDir = path.join(runtimeRoot, 'scripts');
  const spRoot = findStrongholdProtocolRoot({
    isPackaged,
    appRoot,
    runtimeRoot,
    userDataDir,
    exeDir: input.exeDir,
    env,
    configuredSpRoot: input.configuredSpRoot,
    existsSync: input.existsSync,
  });

  return {
    isPackaged,
    appRoot,
    runtimeRoot,
    assetsDir: path.join(runtimeRoot, 'assets'),
    dataDir: path.join(appRoot, 'data'),
    rendererDir: path.join(appRoot, 'renderer'),
    uiDir: path.join(appRoot, 'dist', 'ui'),
    scriptsDir,
    liveCaptureScript: path.join(scriptsDir, 'live-capture.ps1'),
    watchWindowScript: path.join(scriptsDir, 'watch-window.ps1'),
    simWorkerHostScript: path.join(scriptsDir, 'sim-worker-host.mjs'),
    capturerExe: path.join(runtimeRoot, 'bin', 'ak-cap.exe'),
    winHelperExe: path.join(runtimeRoot, 'bin', 'ak-win.exe'),
    placementSolverExe: path.join(runtimeRoot, 'bin', 'sh_place.exe'),
    placementSolverRoot: path.join(runtimeRoot, 'vendor', 'placement-solver'),
    updaterExe: path.join(runtimeRoot, 'bin', 'ak-updater.exe'),
    manifestFile: path.join(runtimeRoot, 'app-manifest.json'),
    writableRoot,
    updatesDir,
    recordsDir,
    exportsDir,
    logsDir,
    selftestDir,
    pluginsDir,
    spRoot,
  };
}

export interface AssetsHealth {
  ok: boolean;
  assetsDir: string;
  exists: boolean;
  enemyIcons: number;
  operatorAvatars: number;
  covenantIcons: number;
  strategyIcons: number;
  careerBanners: number;
  missingDirs: string[];
}

const IMAGE_EXT_RE = /\.(?:png|webp|jpg|jpeg)$/i;

function countImageFiles(dir: string): number {
  try {
    if (!fs.existsSync(dir)) return 0;
    let count = 0;
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      if (entry.isFile() && IMAGE_EXT_RE.test(entry.name)) count += 1;
    }
    return count;
  } catch {
    return 0;
  }
}

/**
 * 检查静态图片素材目录（`resources/assets`）是否完整：
 * 若用户覆盖增量补丁时误删原 `resources` 目录，会丢失 `assets/` 导致敌情/干员头像全空。
 */
export function inspectAssetsHealth(assetsDir: string): AssetsHealth {
  const resolved = path.resolve(assetsDir);
  const exists = fs.existsSync(resolved);
  const enemyIcons = exists ? countImageFiles(path.join(resolved, 'enemy-icons')) : 0;
  const operatorAvatars = exists ? countImageFiles(path.join(resolved, 'operator-avatars')) : 0;
  const covenantIcons = exists ? countImageFiles(path.join(resolved, 'covenant-icons')) : 0;
  const strategyIcons = exists ? countImageFiles(path.join(resolved, 'strategy-icons')) : 0;
  const careerBanners = exists ? countImageFiles(path.join(resolved, 'career')) : 0;
  const missingDirs: string[] = [];
  if (enemyIcons === 0) missingDirs.push('enemy-icons');
  if (operatorAvatars === 0) missingDirs.push('operator-avatars');
  if (covenantIcons === 0) missingDirs.push('covenant-icons');
  if (strategyIcons === 0) missingDirs.push('strategy-icons');
  if (careerBanners === 0) missingDirs.push('career');
  return {
    ok: exists && missingDirs.length === 0,
    assetsDir: resolved,
    exists,
    enemyIcons,
    operatorAvatars,
    covenantIcons,
    strategyIcons,
    careerBanners,
    missingDirs,
  };
}

/** 可迁移的本地对局数据。日志、更新、插件和凭证继续使用各自的原路径。 */
export function localDataPaths(defaults: Pick<AppPaths, 'recordsDir' | 'writableRoot'>, userData: string, root?: string) {
  return root
    ? { root, recordsDir: path.join(root, 'records'), careerDir: root }
    : { root: defaults.writableRoot, recordsDir: defaults.recordsDir, careerDir: userData };
}
