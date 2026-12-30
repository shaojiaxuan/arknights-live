import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { fetchOfficialRelease, latestOfficialTag, validateTag } from './official-release.mjs';
import { loadReleaseEnv, PROJECT_ROOT, publishToQuark } from './publish-quark.mjs';
import { publishUpdate, resolveClientsFromEnv } from './publish-update.mjs';
import { withReleaseLock } from './release-lock.mjs';

export function parseDistributionArgs(argv) {
  const args = { dry: false };
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--dry') args.dry = true;
    else if (argv[i] === '--tag' && !args.tag) args.tag = validateTag(argv[++i]);
    else throw new Error('用法 npm run distribute -- --tag vX.Y.Z [--dry]');
  }
  if (!args.tag) throw new Error('必须提供 --tag vX.Y.Z');
  return args;
}

function older(a, b) {
  const current = a.slice(1).split('.').map(BigInt);
  const previous = b.slice(1).split('.').map(BigInt);
  const index = current.findIndex((n, i) => n !== previous[i]);
  return index !== -1 && current[index] < previous[index];
}

// 不把 HTTP 错误体、签名 URL 或轮换中的 Cookie 传到守护进程日志。
async function step(name, run) {
  try { return await run(); }
  catch (cause) { throw new Error(name + '失败，请核对配置和渠道状态后重试', { cause }); }
}

export async function distribute(opts = {}) {
  const { projectRoot = PROJECT_ROOT, fetchFn = fetch, log = console.log, dry = false, auto = false } = opts;
  return withReleaseLock(projectRoot, async db => {
    const env = opts.env ?? loadReleaseEnv(projectRoot);
    const base = { projectRoot, env, fetchFn, log: () => {} };
    const tag = validateTag(auto ? await step('查询最新正式版', () => (opts.latest ?? latestOfficialTag)(base)) : opts.tag);
    db.exec('CREATE TABLE IF NOT EXISTS delivered (id INTEGER PRIMARY KEY, tag TEXT NOT NULL, receipt TEXT NOT NULL)');
    const last = db.prepare('SELECT tag FROM delivered WHERE id=1').get()?.tag;
    if (last && older(tag, validateTag(last))) throw new Error('拒绝回退到较旧的正式版');
    if (auto && tag === last) return { mode: 'unchanged', tag };

    const clients = opts.clients ?? resolveClientsFromEnv(env, { targets: ['cos', 'r2'], fetchFn });
    if (clients.map(c => c.id).sort().join() !== 'cos,r2') throw new Error('全渠道分发需要同时配置 COS 和 R2');
    if (!dry && !env.QUARK_COOKIE?.trim()) throw new Error('请先配置 QUARK_COOKIE');
    log('正在校验并归档 GitHub Release ' + tag);
    const official = await step('下载或校验官方包', () => (opts.archive ?? fetchOfficialRelease)({ ...base, tag }));
    if (official.tag !== tag || official.version !== tag.slice(1) || !official.files.length)
      throw new Error('官方归档与请求的正式版不一致');
    const version = official.version;
    const update = opts.update ?? publishUpdate;
    const updateOptions = { ...base, clients, tag, official };
    // 双源前置检查先于夸克（尤其是旧版本、缺失产物与同版本内容冲突）。
    await step('双源预检', () => update({ ...updateOptions, dry: true }));
    log('双源预检通过，正在核对夸克上传计划');
    const quark = await step('夸克上传或对账', () => (opts.quark ?? publishToQuark)({
      ...base, version, dry, files: official.files, friendlyNames: false, updateGuide: true,
      skipExisting: true, verify: true, expectedSha256: official.sha256, createShare: false,
    }));
    if (dry) {
      log('预演完成，未写入远端或记录已分发版本');
      return { mode: 'dry', tag, dir: official.dir };
    }
    const expected = official.files.map(file => path.basename(file)).sort();
    if (quark.version !== version || quark.mode !== 'uploaded' ||
      JSON.stringify([...(quark.verifiedFiles ?? [])].sort()) !== JSON.stringify(expected))
      throw new Error('夸克归档对账不完整，停止更新双源');
    log('夸克对账通过，正在发布 COS、R2 并回读');
    const result = await step('双源发布或回读', () => update({ ...updateOptions, dry: false }));
    const latest = result.latestPayload;
    if (result.mode !== 'published' || result.version !== version || latest?.version !== version ||
      [...(result.verifiedTargets ?? [])].sort().join() !== 'cos,r2' ||
      !latest.manifestSha256 || latest.manifestSha256 !== official.sha256['app-manifest.json'] ||
      !latest.patchZip?.sha256 || latest.patchZip.sha256 !== official.sha256[path.basename(official.patchZipPath)] ||
      !latest.portableZip?.sha256 || latest.portableZip.sha256 !== official.sha256[path.basename(official.portableZipPath)])
      throw new Error('双源对账未通过，未登记成功版本');
    const receipt = { tag, sha256: official.sha256, quark: expected, verifiedTargets: result.verifiedTargets,
      verifiedAt: new Date().toISOString() };
    db.prepare('INSERT OR REPLACE INTO delivered VALUES (1, ?, ?)').run(tag, JSON.stringify(receipt));
    return { mode: 'distributed', tag, dir: official.dir, receipt };
  });
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const result = await distribute(parseDistributionArgs(process.argv.slice(2)));
    console.log(result.mode, result.tag, result.dir);
  } catch (err) { console.error(err.message); process.exitCode = 1; }
}
