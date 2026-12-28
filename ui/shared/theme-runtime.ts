/**
 * 渲染层主题包热切换运行时（供 Studio / Overlay / SideRail 三窗复用）。
 *
 * - 零插件时完全不创建 <style> 标签、不设置 data-ak-theme；
 * - 切换主题时通过独立 <style id="ak-plugin-theme"> 原子替换并更新 data-ak-theme；
 * - 二次安全防线：若注入内容异常或 DOM 写入失败，立即清除残留并自动回退默认主题。
 */
import type { ActiveThemePayload } from '../../src/main/plugins/types';

export const PLUGIN_THEME_STYLE_ID = 'ak-plugin-theme';

const RENDERER_FORBIDDEN_RE =
  /(?:[\x00-\x08\x0b\x0c\x0e-\x1f\x7f\u2028\u2029]|<\s*\/?\s*style|<\/|-->|\\|@[a-z-]|(?:-webkit-)?image-set\s*\(|(?<![a-z0-9_-])(?:image|cross-fade|src|element|expression)\s*\(|(?<![a-z0-9_-])(?:javascript|vbscript|data|file|https?|blob|ftp|chrome|devtools|filesystem)\s*:|\/\/)/i;

const RENDERER_SAFE_PLUGIN_URL_RE =
  /url\("ak-plugin:\/\/[a-z0-9][a-z0-9-_]{1,63}\/[A-Za-z0-9._~%:@/+,-]+(?:\?v=[0-9a-f]{1,16})?"\)/g;

export interface ThemeStyleElementLike {
  id: string;
  textContent: string | null;
  setAttribute(name: string, value: string): void;
  remove(): void;
}

export interface ThemeDocumentLike {
  documentElement: {
    dataset: Record<string, string | undefined>;
    removeAttribute(name: string): void;
  };
  head: {
    appendChild(node: ThemeStyleElementLike): unknown;
  } | null;
  getElementById(id: string): ThemeStyleElementLike | null;
  createElement(tag: string): ThemeStyleElementLike;
}

export interface ApplyThemeResult {
  ok: boolean;
  appliedPluginId: string | null;
  error?: string;
}

export function clearPluginTheme(
  doc: Document | ThemeDocumentLike | undefined = typeof document !== 'undefined' ? document : undefined,
): void {
  if (!doc) return;
  const target = doc as ThemeDocumentLike;
  try {
    const existing = target.getElementById(PLUGIN_THEME_STYLE_ID);
    existing?.remove();
  } catch {
    /* ignore */
  }
  try {
    delete target.documentElement.dataset.akTheme;
    target.documentElement.removeAttribute('data-ak-theme');
  } catch {
    /* ignore */
  }
}

export function applyPluginTheme(
  theme: ActiveThemePayload | null | undefined,
  doc: Document | ThemeDocumentLike | undefined = typeof document !== 'undefined' ? document : undefined,
): ApplyThemeResult {
  if (!doc) {
    return { ok: true, appliedPluginId: null };
  }
  const target = doc as ThemeDocumentLike;
  if (!theme) {
    clearPluginTheme(target);
    return { ok: true, appliedPluginId: null };
  }

  if (typeof theme.css !== 'string' || !theme.css.trim() || typeof theme.pluginId !== 'string' || !theme.pluginId.trim()) {
    clearPluginTheme(target);
    return { ok: false, appliedPluginId: null, error: '主题包数据无效，已自动回退默认主题' };
  }

  // 渲染层纵深校验（仅剥离严格编码的合法 ak-plugin:// url 后检查）
  const scrubbed = theme.css.replace(RENDERER_SAFE_PLUGIN_URL_RE, '__SAFE_PLUGIN_URL__');
  if (RENDERER_FORBIDDEN_RE.test(scrubbed)) {
    clearPluginTheme(target);
    return { ok: false, appliedPluginId: null, error: '主题样式包含高危语法，已拦截并回退默认主题' };
  }

  try {
    let styleEl = target.getElementById(PLUGIN_THEME_STYLE_ID);
    if (!styleEl) {
      if (!target.head) {
        clearPluginTheme(target);
        return { ok: false, appliedPluginId: null, error: '文档头部未就绪，已回退默认主题' };
      }
      styleEl = target.createElement('style');
      styleEl.id = PLUGIN_THEME_STYLE_ID;
      target.head.appendChild(styleEl);
    }
    styleEl.setAttribute('data-plugin-id', theme.pluginId);
    styleEl.setAttribute('data-revision', String(theme.revision));
    styleEl.textContent = theme.css;
    target.documentElement.dataset.akTheme = theme.pluginId;
    return { ok: true, appliedPluginId: theme.pluginId };
  } catch (err) {
    clearPluginTheme(target);
    return {
      ok: false,
      appliedPluginId: null,
      error: `应用主题失败，已回退默认主题: ${err instanceof Error ? err.message : String(err)}`,
    };
  }
}

export interface PluginThemeBridgeLike {
  getPluginTheme?: () => Promise<ActiveThemePayload | null>;
  onPluginTheme?: (cb: (theme: ActiveThemePayload | null) => void) => () => void;
}

/**
 * 在任意窗口（Studio / Overlay / SideRail）中一行挂载主题热同步。
 * 返回清理函数，可直接用于 useEffect。
 */
export function mountPluginThemeSync(
  bridge: PluginThemeBridgeLike | undefined,
  opts?: {
    doc?: Document | ThemeDocumentLike;
    onError?: (err: string) => void;
  },
): () => void {
  if (!bridge) return () => {};
  let alive = true;
  let receivedPush = false;

  const handleTheme = (theme: ActiveThemePayload | null) => {
    if (!alive) return;
    const res = applyPluginTheme(theme, opts?.doc);
    if (!res.ok && res.error) {
      opts?.onError?.(res.error);
    }
  };

  const unsub =
    bridge.onPluginTheme?.((theme) => {
      receivedPush = true;
      handleTheme(theme);
    }) ?? (() => {});

  void bridge
    .getPluginTheme?.()
    .then((initial) => {
      if (alive && !receivedPush) handleTheme(initial ?? null);
    })
    .catch(() => {
      if (alive && !receivedPush) clearPluginTheme(opts?.doc);
    });

  return () => {
    alive = false;
    unsub();
  };
}
