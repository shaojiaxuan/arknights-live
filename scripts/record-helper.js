/**
 * 测试录包分层加载工具：
 *  - Layer 1（公开脱敏样例）：scripts/fixtures/records/*.jsonl，随仓库分发，外部贡献者与 CI 均可直接运行；
 *  - Layer 2（维护者私有录包）：records/*.jsonl（.gitignore 忽略），本地存在且未禁用时自动纳入回归；
 *    外部贡献者即使在本地 records/ 自录了若干局，也不会因缺少维护者历史归档而触发误报。
 */
const fs = require('node:fs');
const path = require('node:path');

const ROOT_DIR = path.resolve(__dirname, '..');
const FIXTURE_RECORDS_DIR = path.join(__dirname, 'fixtures', 'records');
const PRIVATE_RECORDS_DIR = path.join(ROOT_DIR, 'records');

function envTruthy(name) {
  const v = String(process.env[name] ?? '').trim().toLowerCase();
  return v === '1' || v === 'true';
}

function isPrivateRecordsDisabled() {
  return envTruthy('AK_TEST_NO_PRIVATE_RECORDS');
}

function isPrivateArchiveRequired() {
  return !isPrivateRecordsDisabled() && envTruthy('AK_TEST_REQUIRE_PRIVATE_ARCHIVE');
}

function isRegularFile(filePath) {
  try {
    return fs.statSync(filePath).isFile();
  } catch {
    return false;
  }
}

/** 轻量列举目录下的 .jsonl 文件（仅 readdirSync，不做全量 JSON.parse）。 */
function listJsonlEntries(dir, tier, descending = false) {
  if (!fs.existsSync(dir)) return [];
  const names = fs.readdirSync(dir)
    .filter((f) => f.endsWith('.jsonl') && isRegularFile(path.join(dir, f)))
    .sort();
  if (descending) names.reverse();
  return names.map((f) => ({
    file: path.join(dir, f),
    name: f.replace(/\.jsonl$/i, ''),
    tier,
  }));
}

function listPublicFixtureRecords() {
  return listJsonlEntries(FIXTURE_RECORDS_DIR, 'public', false);
}

function listPrivateRecords() {
  if (isPrivateRecordsDisabled()) return [];
  return listJsonlEntries(PRIVATE_RECORDS_DIR, 'private', true);
}

function hasPrivateRecords() {
  return listPrivateRecords().length > 0;
}

/**
 * 判断本地是否存在维护者全套历史归档（而非外部贡献者自录的 1~2 局）。
 * 仅当关键跨期归档均存在，或显式设置 AK_TEST_REQUIRE_PRIVATE_ARCHIVE=1 时返回 true。
 */
function hasMaintainerArchive() {
  if (isPrivateRecordsDisabled()) return false;
  if (isPrivateArchiveRequired()) return true;
  return Boolean(
    tryResolvePrivateRecord('2026-11-18')
    && tryResolvePrivateRecord('2026-11-26_21-17-00')
    && tryResolvePrivateRecord('2026-12-05_17-49-21'),
  );
}

/**
 * 返回当前环境可用的全部测试录包（始终含公开样例；未禁用且存在时追加本地 records/）。
 * 每项均带 tier: 'public' | 'private'，便于测试脚本分层统计阈值。
 */
function listAllTestRecords() {
  return [...listPublicFixtureRecords(), ...listPrivateRecords()];
}

function resolveFixtureRecord(name) {
  if (typeof name !== 'string' || !name.trim()) {
    throw new Error('resolveFixtureRecord 需要非空文件名');
  }
  const exact = path.join(FIXTURE_RECORDS_DIR, name);
  if (isRegularFile(exact)) return exact;
  throw new Error(`找不到公开测试样例 "${name}"（目录：${FIXTURE_RECORDS_DIR}）`);
}

function tryResolvePrivateRecord(prefixOrName) {
  if (isPrivateRecordsDisabled() || !fs.existsSync(PRIVATE_RECORDS_DIR)) return null;
  if (typeof prefixOrName !== 'string' || !prefixOrName.trim()) return null;
  const exact = path.join(PRIVATE_RECORDS_DIR, prefixOrName);
  if (isRegularFile(exact)) return exact;
  const key = prefixOrName.replace(/(_live|_sample)?\.jsonl$/i, '').replace(/_联合终极$/, '');
  if (!key) return null;
  const hit = fs.readdirSync(PRIVATE_RECORDS_DIR)
    .filter((f) => f.endsWith('.jsonl') && isRegularFile(path.join(PRIVATE_RECORDS_DIR, f)))
    .sort()
    .find((f) => f.startsWith(key));
  return hit ? path.join(PRIVATE_RECORDS_DIR, hit) : null;
}

/** 按时间戳前缀定位 records/ 中的对局文件（向后兼容旧脚本；私有录包不可用时若传公开样例名亦可解析）。 */
function resolveRecord(prefixOrName) {
  const priv = tryResolvePrivateRecord(prefixOrName);
  if (priv) return priv;
  if (typeof prefixOrName === 'string' && prefixOrName.trim()) {
    const pub = path.join(FIXTURE_RECORDS_DIR, prefixOrName);
    if (isRegularFile(pub)) return pub;
  }
  throw new Error(`找不到前缀为 "${prefixOrName}" 的对局记录`);
}

function skipPrivate(label) {
  const reason = isPrivateRecordsDisabled()
    ? 'AK_TEST_NO_PRIVATE_RECORDS=1'
    : 'missing maintainer archive in records/';
  console.log(`SKIP [private] ${label} (${reason})`);
}

module.exports = {
  ROOT_DIR,
  FIXTURE_RECORDS_DIR,
  PRIVATE_RECORDS_DIR,
  isPrivateRecordsDisabled,
  isPrivateArchiveRequired,
  hasPrivateRecords,
  hasMaintainerArchive,
  listPublicFixtureRecords,
  listPrivateRecords,
  listAllTestRecords,
  resolveFixtureRecord,
  tryResolvePrivateRecord,
  resolveRecord,
  skipPrivate,
};
