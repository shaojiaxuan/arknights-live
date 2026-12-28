// 发布前以正式包清单独立验收，避免打包与校验共用错误的资源哈希。
const fs = require('node:fs');
const { createHash } = require('node:crypto');
const { computeManifestDiff, extractZipEntries } = require('../dist/main/updater');

function verifyPatch(zip, manifestBytes, bases) {
  const target = JSON.parse(manifestBytes);
  const entries = extractZipEntries(zip);
  if (!entries.get('resources/app-manifest.json')?.equals(manifestBytes)) {
    throw new Error('补丁内清单与发布清单不一致');
  }
  const required = new Set();
  for (const base of bases) {
    if (base.schemaVersion !== 1 || !base.files || !base.appVersion ||
        base.arch !== target.arch || base.electronVersion !== target.electronVersion) {
      throw new Error('补丁基线格式、架构或 Electron 版本不匹配');
    }
    for (const { rel } of computeManifestDiff(base, target).changed) required.add(rel);
    // 0.2.7 清单曾声明实际未分发的资源，保留该版本的补发检查。
    if (base.appVersion === '0.2.7') {
      const assets = require('./patch-assets.json');
      for (const [rel, meta] of Object.entries(target.files)) {
        if (rel.startsWith('assets/') && assets.sha256[rel] !== meta.sha256) required.add(rel);
      }
    }
  }
  const errors = [];
  for (const [rel, meta] of Object.entries(target.files)) {
    const data = entries.get('resources/' + rel);
    if (!data) {
      if (required.has(rel)) errors.push('缺少 ' + rel);
    } else if (data.length !== meta.size || createHash('sha256').update(data).digest('hex') !== meta.sha256) {
      errors.push('内容不匹配 ' + rel);
    }
  }
  if (errors.length) throw new Error('补丁完整性检查失败\n' + errors.join('\n'));
  return required.size;
}

module.exports = { verifyPatch };

if (require.main === module) {
  const [zip, manifest, minimum, extra] = process.argv.slice(2);
  const base = JSON.parse(fs.readFileSync(minimum));
  if (base.appVersion !== require('./patch-assets.json').appVersion) {
    throw new Error('最低支持版本与正式基线清单不一致');
  }
  const bases = [base];
  if (extra) bases.push(JSON.parse(fs.readFileSync(extra)));
  const count = verifyPatch(fs.readFileSync(zip), fs.readFileSync(manifest), bases);
  console.log('补丁覆盖基线 ' + bases.map(b => b.appVersion).join(', ') + ' 所需的 ' + count + ' 个文件');
}
