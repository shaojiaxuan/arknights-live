/**
 * Tier 1 声明式主题包 CSS 严格白名单解析与净化器。
 *
 * 安全保证（Fail-Closed）：
 * - 拒绝全部 ASCII 控制字符（含 \f 换页符防 CSS §3.3 换行断串绕过）与 U+2028/U+2029；
 * - 字符串感知去注释，拒绝引号内换行与反斜杠转义；
 * - 拒绝所有 @ 规则（@import / @font-face / @keyframes / @media 等）；
 * - 仅允许受控顶层作用域选择器（:root / .career / .ov-stage / .ov-tactical / .ov-hud / .rail-shell / .st-app）；
 * - 块内仅允许 CSS 自定义属性声明（--token: value），拒绝任意布局/定位/隐藏/伪类样式注入；
 * - 拒绝 image-set() / cross-fade() / image() / src() / element() / expression() / 任意外链协议；
 * - url(...) 采用引号感知扫描，仅允许本插件内白名单图片，并重写为严格编码的 ak-plugin://<id>/<rel>。
 */
import * as crypto from 'node:crypto';
import * as fs from 'node:fs';
import {
  ALLOWED_IMAGE_MIME,
  MAX_ASSET_FILE_BYTES,
  SAFE_PLUGIN_URL_CSS_RE,
  buildPluginAssetUrl,
  parsePluginAssetUrl,
  resolveSafePluginFile,
} from './security';

export const ALLOWED_THEME_SELECTORS = new Set<string>([
  ':root',
  '.career',
  '.ov-stage',
  '.ov-tactical',
  '.ov-hud',
  '.rail-shell',
  '.st-app',
]);

const CUSTOM_PROP_RE = /^--[a-zA-Z0-9_-]{1,64}$/;
const MAX_BLOCKS = 100;
const MAX_DECLARATIONS = 300;
const MAX_ERRORS = 20;
const MAX_VALUE_LENGTH = 512;

// 拒绝全部非空白控制字符（尤其是 \x0c 换页符，Chromium CSS 解析器会将其归一化为 \n 从而破坏引号边界）
const FORBIDDEN_CTRL_RE = /[\x00-\x08\x0b\x0c\x0e-\x1f\x7f\u2028\u2029]/;

const FORBIDDEN_VALUE_PATTERNS: ReadonlyArray<{ re: RegExp; reason: string }> = [
  { re: /<\s*\/?\s*style/i, reason: '禁止包含 style 标签片段' },
  { re: /<\/|-->/i, reason: '禁止包含 HTML 闭合序列' },
  { re: /\\/, reason: '禁止 CSS 反斜杠转义序列' },
  { re: /;/, reason: 'Token 值内禁止包含分号' },
  { re: /[{}]/, reason: 'Token 值内禁止包含大括号' },
  { re: /(?:-webkit-)?image-set\s*\(/i, reason: '禁止 image-set() 函数' },
  { re: /\b(?:image|cross-fade|src|element|expression)\s*\(/i, reason: '禁止高危 CSS 资源/脚本函数' },
  { re: /@import\b/i, reason: '禁止 @import' },
  { re: /\b(?:behavior|-moz-binding)\b/i, reason: '禁止旧版脚本绑定属性' },
  { re: /\/\//, reason: '禁止协议相对外链' },
  { re: /[a-z][a-z0-9+.-]*\s*:/i, reason: '禁止任意外部或非白名单协议（如 http/file/data/blob/javascript）' },
];

export interface SanitizeThemeCssResult {
  ok: boolean;
  css: string;
  tokenCount: number;
  errors: string[];
  warnings: string[];
}

/** 字符串感知的 CSS 注释清理器：跳过引号内的 /*，并拒绝未闭合引号或引号内换行。 */
function stripCssComments(raw: string): { ok: true; text: string } | { ok: false; error: string } {
  let out = '';
  let i = 0;
  let quote: '"' | "'" | null = null;
  while (i < raw.length) {
    const ch = raw[i];
    if (quote) {
      if (ch === '\\') {
        return { ok: false, error: '主题包 CSS 字符串禁止使用反斜杠转义' };
      }
      if (ch === '\n' || ch === '\r') {
        return { ok: false, error: '主题包 CSS 字符串内禁止换行' };
      }
      if (ch === quote) quote = null;
      out += ch;
      i += 1;
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      out += ch;
      i += 1;
      continue;
    }
    if (ch === '/' && raw[i + 1] === '*') {
      const end = raw.indexOf('*/', i + 2);
      if (end < 0) {
        return { ok: false, error: 'CSS 存在未闭合的 /* 注释' };
      }
      out += ' ';
      i = end + 2;
      continue;
    }
    out += ch;
    i += 1;
  }
  if (quote) {
    return { ok: false, error: 'CSS 存在未闭合的字符串引号' };
  }
  return { ok: true, text: out };
}

function parseTopLevelBlocks(text: string): { ok: true; blocks: Array<{ selector: string; body: string }> } | { ok: false; error: string } {
  const blocks: Array<{ selector: string; body: string }> = [];
  let i = 0;
  const len = text.length;

  while (i < len) {
    while (i < len && /\s/.test(text[i])) i += 1;
    if (i >= len) break;

    if (blocks.length >= MAX_BLOCKS) {
      return { ok: false, error: `主题 CSS 选择器块数量超过上限 (${MAX_BLOCKS})` };
    }

    if (text[i] === '@') {
      return { ok: false, error: '主题包禁止使用 @ 规则（如 @import / @font-face / @media）' };
    }

    const openBrace = text.indexOf('{', i);
    if (openBrace < 0) {
      return { ok: false, error: 'CSS 语法错误：存在未闭合的选择器或多余内容' };
    }

    const selector = text.slice(i, openBrace).trim();
    if (!selector) {
      return { ok: false, error: 'CSS 语法错误：空选择器块' };
    }
    if (selector.includes('}') || selector.includes(';')) {
      return { ok: false, error: `CSS 选择器语法非法: ${selector.slice(0, 60)}` };
    }

    let depth = 1;
    let j = openBrace + 1;
    let quote: '"' | "'" | null = null;
    while (j < len && depth > 0) {
      const ch = text[j];
      if (quote) {
        if (ch === '\\') {
          return { ok: false, error: '主题包 CSS 禁止使用反斜杠转义' };
        }
        if (ch === '\n' || ch === '\r') {
          return { ok: false, error: '主题包 CSS 字符串内禁止换行' };
        }
        if (ch === quote) quote = null;
      } else {
        if (ch === '"' || ch === "'") {
          quote = ch;
        } else if (ch === '{') {
          return { ok: false, error: `主题包禁止嵌套大括号块（位于 ${selector}）` };
        } else if (ch === '}') {
          depth -= 1;
          if (depth === 0) break;
        }
      }
      j += 1;
    }

    if (depth !== 0) {
      return { ok: false, error: `CSS 语法错误：${selector} 缺少闭合 }` };
    }

    blocks.push({ selector, body: text.slice(openBrace + 1, j) });
    i = j + 1;
  }

  return { ok: true, blocks };
}

function splitDeclarations(body: string): { ok: true; items: string[] } | { ok: false; error: string } {
  const items: string[] = [];
  let cur = '';
  let quote: '"' | "'" | null = null;
  let parenDepth = 0;

  for (let i = 0; i < body.length; i++) {
    const ch = body[i];
    if (quote) {
      if (ch === '\\') return { ok: false, error: '主题包 CSS 禁止使用反斜杠转义' };
      if (ch === '\n' || ch === '\r') return { ok: false, error: '主题包 CSS 字符串内禁止换行' };
      if (ch === quote) quote = null;
      cur += ch;
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      cur += ch;
      continue;
    }
    if (ch === '(') {
      parenDepth += 1;
      cur += ch;
      continue;
    }
    if (ch === ')') {
      parenDepth -= 1;
      if (parenDepth < 0) return { ok: false, error: 'CSS 括号不匹配' };
      cur += ch;
      continue;
    }
    if (ch === ';' && parenDepth === 0) {
      const trimmed = cur.trim();
      if (trimmed) items.push(trimmed);
      cur = '';
      continue;
    }
    cur += ch;
  }

  if (quote) return { ok: false, error: 'CSS 字符串未闭合' };
  if (parenDepth !== 0) return { ok: false, error: 'CSS 括号未闭合' };
  const tail = cur.trim();
  if (tail) items.push(tail);
  return { ok: true, items };
}

/** 将引号外的多行空白（如多行 linear-gradient）折叠为单空格，保持输出整洁安全。 */
function collapseUnquotedWhitespace(val: string): string {
  let out = '';
  let quote: '"' | "'" | null = null;
  let prevSpace = false;

  for (let i = 0; i < val.length; i++) {
    const ch = val[i];
    if (quote) {
      if (ch === quote) quote = null;
      out += ch;
      prevSpace = false;
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      out += ch;
      prevSpace = false;
      continue;
    }
    if (/\s/.test(ch)) {
      if (!prevSpace) {
        out += ' ';
        prevSpace = true;
      }
      continue;
    }
    out += ch;
    prevSpace = false;
  }

  return out.trim();
}

/** 引号感知的 url(...) 扫描与重写：支持引号内含括号的合法文件名，严格校验并重写为 ak-plugin://。 */
function rewriteAndValidateUrls(
  rawValue: string,
  pluginId: string,
  pluginDir: string,
): { ok: true; value: string } | { ok: false; error: string } {
  let out = '';
  let i = 0;
  let quote: '"' | "'" | null = null;
  const len = rawValue.length;

  while (i < len) {
    const ch = rawValue[i];
    if (quote) {
      if (ch === quote) quote = null;
      out += ch;
      i += 1;
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      out += ch;
      i += 1;
      continue;
    }

    // 匹配非标识符边界后的 url(
    const prevCh = i > 0 ? rawValue[i - 1] : '';
    const isBoundary = !prevCh || !/[a-zA-Z0-9_-]/.test(prevCh);
    if (isBoundary && rawValue.slice(i, i + 3).toLowerCase() === 'url') {
      let k = i + 3;
      while (k < len && /\s/.test(rawValue[k])) k += 1;
      if (k < len && rawValue[k] === '(') {
        let m = k + 1;
        while (m < len && /\s/.test(rawValue[m])) m += 1;

        let inner = '';
        if (m < len && (rawValue[m] === '"' || rawValue[m] === "'")) {
          const q = rawValue[m];
          const closeQ = rawValue.indexOf(q, m + 1);
          if (closeQ < 0) return { ok: false, error: 'url() 字符串未闭合' };
          inner = rawValue.slice(m + 1, closeQ).trim();
          let afterQ = closeQ + 1;
          while (afterQ < len && /\s/.test(rawValue[afterQ])) afterQ += 1;
          if (afterQ >= len || rawValue[afterQ] !== ')') {
            return { ok: false, error: 'url() 引号后存在非法参数或缺少闭合括号' };
          }
          i = afterQ + 1;
        } else {
          const closeP = rawValue.indexOf(')', m);
          if (closeP < 0) return { ok: false, error: 'url() 缺少闭合括号' };
          inner = rawValue.slice(m, closeP).trim();
          if (!inner || /[\s"'()]/.test(inner)) {
            return { ok: false, error: `url() 参数语法非法: ${inner}` };
          }
          i = closeP + 1;
        }

        if (!inner) {
          return { ok: false, error: 'url() 参数不能为空' };
        }

        let relPath: string;
        if (/^[a-z][a-z0-9+.-]*:/i.test(inner)) {
          const parsed = parsePluginAssetUrl(inner);
          if (!parsed || parsed.pluginId !== pluginId) {
            return { ok: false, error: `url() 仅允许引用本插件静态资源，已拦截: ${inner}` };
          }
          relPath = parsed.relPath;
        } else {
          relPath = inner;
        }

        const safeFile = resolveSafePluginFile(pluginDir, relPath, {
          allowedExtensions: ALLOWED_IMAGE_MIME,
          maxBytes: MAX_ASSET_FILE_BYTES,
        });
        if (!safeFile.ok) {
          return { ok: false, error: `主题图片资源校验失败 (${inner}): ${safeFile.error}` };
        }

        let versionHash = '';
        try {
          const buf = fs.readFileSync(safeFile.realPath);
          versionHash = crypto.createHash('sha256').update(buf).digest('hex').slice(0, 8);
        } catch {
          return { ok: false, error: `主题图片资源不可读取 (${inner})` };
        }

        const safeUrl = buildPluginAssetUrl(pluginId, safeFile.relPath, versionHash);
        out += `url("${safeUrl}")`;
        continue;
      }
    }

    out += ch;
    i += 1;
  }

  // 二次确认剥离合法重写后的 url(...) 后无漏网的 url(
  const remainder = out.replace(SAFE_PLUGIN_URL_CSS_RE, '__SAFE_PLUGIN_URL__');
  if (/\burl\s*\(/i.test(remainder)) {
    return { ok: false, error: '存在无法解析的 url() 表达式' };
  }

  return { ok: true, value: out };
}

function validateValueSecurity(value: string): string | null {
  if (!value) return 'Token 值不能为空';
  if (value.length > MAX_VALUE_LENGTH) return `Token 值超过长度上限 (${MAX_VALUE_LENGTH})`;
  const scrubbed = value.replace(SAFE_PLUGIN_URL_CSS_RE, '__SAFE_PLUGIN_URL__');
  for (const rule of FORBIDDEN_VALUE_PATTERNS) {
    if (rule.re.test(scrubbed)) return rule.reason;
  }
  return null;
}

export function sanitizeThemeCss(rawCss: string, pluginId: string, pluginDir: string): SanitizeThemeCssResult {
  const errors: string[] = [];
  const warnings: string[] = [];

  if (typeof rawCss !== 'string' || !rawCss.trim()) {
    return { ok: false, css: '', tokenCount: 0, errors: ['主题 CSS 文件为空'], warnings };
  }
  if (FORBIDDEN_CTRL_RE.test(rawCss)) {
    return { ok: false, css: '', tokenCount: 0, errors: ['主题 CSS 包含非法控制字符'], warnings };
  }

  const stripped = stripCssComments(rawCss);
  if (!stripped.ok) {
    return { ok: false, css: '', tokenCount: 0, errors: [stripped.error], warnings };
  }

  const parsedBlocks = parseTopLevelBlocks(stripped.text);
  if (!parsedBlocks.ok) {
    return { ok: false, css: '', tokenCount: 0, errors: [parsedBlocks.error], warnings };
  }

  const sanitizedBlocks: string[] = [];
  let tokenCount = 0;

  outer: for (const block of parsedBlocks.blocks) {
    if (errors.length >= MAX_ERRORS) break;

    const selectorParts = block.selector
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    if (selectorParts.length === 0) {
      errors.push('存在空选择器');
      continue;
    }
    for (const sel of selectorParts) {
      if (!ALLOWED_THEME_SELECTORS.has(sel)) {
        errors.push(`不允许的 CSS 选择器: "${sel}"（仅支持 ${[...ALLOWED_THEME_SELECTORS].join(', ')}）`);
        if (errors.length >= MAX_ERRORS) break outer;
      }
    }

    const decls = splitDeclarations(block.body);
    if (!decls.ok) {
      errors.push(`${block.selector}: ${decls.error}`);
      continue;
    }

    const validLines: string[] = [];
    for (const item of decls.items) {
      if (errors.length >= MAX_ERRORS) break outer;

      const colonIdx = item.indexOf(':');
      if (colonIdx <= 0) {
        errors.push(`${block.selector}: 非法声明 "${item.slice(0, 48)}"`);
        continue;
      }
      const prop = item.slice(0, colonIdx).trim();
      const rawVal = collapseUnquotedWhitespace(item.slice(colonIdx + 1));

      if (!CUSTOM_PROP_RE.test(prop)) {
        errors.push(`${block.selector}: 仅允许覆写 --* CSS Token，已拒绝属性 "${prop}"`);
        continue;
      }

      if (tokenCount >= MAX_DECLARATIONS) {
        errors.push(`Token 声明数超过上限 (${MAX_DECLARATIONS})`);
        break outer;
      }

      const rewritten = rewriteAndValidateUrls(rawVal, pluginId, pluginDir);
      if (!rewritten.ok) {
        errors.push(`${prop}: ${rewritten.error}`);
        continue;
      }

      const secErr = validateValueSecurity(rewritten.value);
      if (secErr) {
        errors.push(`${prop}: ${secErr}`);
        continue;
      }

      tokenCount += 1;
      validLines.push(`  ${prop}: ${rewritten.value};`);
    }

    if (validLines.length > 0) {
      sanitizedBlocks.push(`${selectorParts.join(', ')} {\n${validLines.join('\n')}\n}`);
    }
  }

  if (errors.length > 0) {
    return { ok: false, css: '', tokenCount: 0, errors, warnings };
  }
  if (tokenCount === 0) {
    return { ok: false, css: '', tokenCount: 0, errors: ['主题包未包含任何有效的 CSS Token 声明'], warnings };
  }

  return {
    ok: true,
    css: sanitizedBlocks.join('\n\n') + '\n',
    tokenCount,
    errors: [],
    warnings,
  };
}
