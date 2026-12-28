/** 副机单次保活。仅更新已有本地会话，不创建分享、不上传、不调用 gh。 */
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { PROJECT_ROOT, QuarkClient, loadReleaseEnv, upsertEnvFileKey } from './publish-quark.mjs';
import { withReleaseLock } from './release-lock.mjs';

export async function keepQuarkAlive({ projectRoot = PROJECT_ROOT, env, fetchFn, log = console.log } = {}) {
  let client;
  try {
    const cookie = (env ?? loadReleaseEnv(projectRoot)).QUARK_COOKIE;
    client = new QuarkClient({ cookie, fetchFn });
    const original = client.cookie;
    await client.checkAuth({ requireMember: true });
    if (client.cookieRotated) {
      // 认证完整通过后再落盘，避免失败响应或临时环境变量覆盖本地登录态。
      const saved = upsertEnvFileKey(path.join(projectRoot, '.env.release'), 'QUARK_COOKIE', client.cookie, {
        expectedValue: original,
      });
      if (!saved) throw new Error('本地凭证不匹配');
    }
  } catch (error) {
    if (error?.isAuth) throw new Error('夸克登录失效，请重新扫码登录');
    throw new Error('夸克保活失败，请检查网络、本地凭证和文件权限');
  }
  log(client.cookieRotated ? '[OK] 夸克会话已续期并保存' : '[OK] 夸克会话有效，无需更新');
  return { ok: true, cookieRotated: client.cookieRotated, saved: client.cookieRotated };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    if (process.argv.length !== 2) throw new Error('保活脚本不接受命令行参数');
    await withReleaseLock(PROJECT_ROOT, () => keepQuarkAlive());
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
