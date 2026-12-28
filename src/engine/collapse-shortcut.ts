export const DEFAULT_COLLAPSE_SHORTCUT = 'F7';
export const DEFAULT_EXPAND_SHORTCUT = '`';

export type ShortcutKeyGroup = 'symbol' | 'fn' | 'nav' | 'numpad' | 'alnum' | 'special';
/** 兼容旧类型导出名。 */
export type ExpandShortcutGroup = ShortcutKeyGroup;

export interface ShortcutKeyDef {
  /** 规范化展示与持久化键名（如 '`', 'F7', 'Num0', 'Num+', 'PageDown', 'E', 'Space'）。 */
  value: string;
  label: string;
  /** DOM KeyboardEvent.code */
  code: string;
  /** Win32 Virtual-Key code */
  vk: number;
  /** Electron globalShortcut Accelerator 主键名（缺省与 value 相同） */
  electronKey?: string;
  group: ShortcutKeyGroup;
  /** 保守模式：是否要求必须搭配组合修饰键（Alt 或 Ctrl+Shift） */
  requiresCombo?: boolean;
  aliases?: string[];
}

export type ExpandShortcutKeyDef = ShortcutKeyDef;

const FUNCTION_KEY_DEFS: ShortcutKeyDef[] = [
  ...[1, 2, 3, 4, 5, 6, 7].map((n) => ({
    value: `F${n}`,
    label: `F${n}`,
    code: `F${n}`,
    vk: 0x6f + n,
    group: 'fn' as const,
  })),
  { value: 'F11', label: 'F11', code: 'F11', vk: 0x7a, group: 'fn' },
];

const SYMBOL_KEY_DEFS: ShortcutKeyDef[] = [
  { value: '`', label: '` (反引号)', code: 'Backquote', vk: 0xc0, group: 'symbol', aliases: ['BACKQUOTE'] },
  { value: '-', label: '- (减号)', code: 'Minus', vk: 0xbd, group: 'symbol', aliases: ['MINUS'] },
  { value: '=', label: '= (等号)', code: 'Equal', vk: 0xbb, group: 'symbol', aliases: ['EQUAL'] },
  { value: '[', label: '[ (左方括号)', code: 'BracketLeft', vk: 0xdb, group: 'symbol', aliases: ['BRACKETLEFT'] },
  { value: ']', label: '] (右方括号)', code: 'BracketRight', vk: 0xdd, group: 'symbol', aliases: ['BRACKETRIGHT'] },
  { value: '\\', label: '\\ (反斜杠)', code: 'Backslash', vk: 0xdc, group: 'symbol', aliases: ['BACKSLASH'] },
  { value: ';', label: '; (分号)', code: 'Semicolon', vk: 0xba, group: 'symbol', aliases: ['SEMICOLON'] },
  { value: "'", label: "' (单引号)", code: 'Quote', vk: 0xde, group: 'symbol', aliases: ['QUOTE'] },
  { value: ',', label: ', (逗号)', code: 'Comma', vk: 0xbc, group: 'symbol', aliases: ['COMMA'] },
  { value: '.', label: '. (句号)', code: 'Period', vk: 0xbe, group: 'symbol', aliases: ['PERIOD'] },
  { value: '/', label: '/ (斜杠)', code: 'Slash', vk: 0xbf, group: 'symbol', aliases: ['SLASH'] },
];

const NAV_KEY_DEFS: ShortcutKeyDef[] = [
  { value: 'Insert', label: 'Insert', code: 'Insert', vk: 0x2d, group: 'nav', aliases: ['INS'] },
  { value: 'Home', label: 'Home', code: 'Home', vk: 0x24, group: 'nav' },
  { value: 'End', label: 'End', code: 'End', vk: 0x23, group: 'nav' },
  { value: 'PageUp', label: 'PageUp', code: 'PageUp', vk: 0x21, group: 'nav', aliases: ['PGUP'] },
  { value: 'PageDown', label: 'PageDown', code: 'PageDown', vk: 0x22, group: 'nav', aliases: ['PGDN'] },
];

const NUMPAD_KEY_DEFS: ShortcutKeyDef[] = [
  ...Array.from({ length: 10 }, (_, i) => ({
    value: `Num${i}`,
    label: `小键盘 ${i}`,
    code: `Numpad${i}`,
    vk: 0x60 + i,
    electronKey: `num${i}`,
    group: 'numpad' as const,
    aliases: [`NUMPAD${i}`],
  })),
  { value: 'NumAdd', label: '小键盘 +', code: 'NumpadAdd', vk: 0x6b, electronKey: 'numadd', group: 'numpad', aliases: ['NUM+', 'NUMPADADD'] },
  { value: 'NumSub', label: '小键盘 -', code: 'NumpadSubtract', vk: 0x6d, electronKey: 'numsub', group: 'numpad', aliases: ['NUM-', 'NUMPADSUBTRACT'] },
  { value: 'NumMult', label: '小键盘 *', code: 'NumpadMultiply', vk: 0x6a, electronKey: 'nummult', group: 'numpad', aliases: ['NUM*', 'NUMPADMULTIPLY'] },
  { value: 'NumDiv', label: '小键盘 /', code: 'NumpadDivide', vk: 0x6f, electronKey: 'numdiv', group: 'numpad', aliases: ['NUM/', 'NUMPADDIVIDE'] },
  { value: 'NumDec', label: '小键盘 .', code: 'NumpadDecimal', vk: 0x6e, electronKey: 'numdec', group: 'numpad', aliases: ['NUM.', 'NUMPADDECIMAL'] },
];

const ALNUM_KEY_DEFS: ShortcutKeyDef[] = [
  ...Array.from({ length: 26 }, (_, i) => {
    const ch = String.fromCharCode(65 + i);
    return { value: ch, label: ch, code: `Key${ch}`, vk: 0x41 + i, group: 'alnum' as const, requiresCombo: true };
  }),
  ...Array.from({ length: 10 }, (_, i) => {
    const ch = String(i);
    return { value: ch, label: ch, code: `Digit${ch}`, vk: 0x30 + i, group: 'alnum' as const, requiresCombo: true };
  }),
];

const SPECIAL_KEY_DEFS: ShortcutKeyDef[] = [
  { value: 'Tab', label: 'Tab', code: 'Tab', vk: 0x09, group: 'special', requiresCombo: true },
  { value: 'Space', label: 'Space', code: 'Space', vk: 0x20, group: 'special', requiresCombo: true },
];

export const SHORTCUT_KEYS: readonly ShortcutKeyDef[] = [
  ...SYMBOL_KEY_DEFS,
  ...FUNCTION_KEY_DEFS,
  ...NAV_KEY_DEFS,
  ...NUMPAD_KEY_DEFS,
  ...ALNUM_KEY_DEFS,
  ...SPECIAL_KEY_DEFS,
];

export const EXPAND_SHORTCUT_KEYS: readonly ShortcutKeyDef[] = SHORTCUT_KEYS;

const KEY_BY_TOKEN = new Map<string, ShortcutKeyDef>();
const KEY_BY_CODE = new Map<string, ShortcutKeyDef>();
for (const def of SHORTCUT_KEYS) {
  KEY_BY_TOKEN.set(def.value.toUpperCase(), def);
  KEY_BY_TOKEN.set(def.code.toUpperCase(), def);
  if (def.electronKey) KEY_BY_TOKEN.set(def.electronKey.toUpperCase(), def);
  KEY_BY_CODE.set(def.code, def);
  if (def.aliases) {
    for (const alias of def.aliases) KEY_BY_TOKEN.set(alias.toUpperCase(), def);
  }
}

const MOD_ORDER = ['Ctrl', 'Alt', 'Shift'] as const;

export interface ParsedShortcut {
  accelerator: string;
  electronAccelerator: string;
  key: string;
  code: string;
  vk: number;
  mods: number; // Win32 bitmask: MOD_ALT=1, MOD_CONTROL=2, MOD_SHIFT=4
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  group: ShortcutKeyGroup;
}

function parseModifierTokens(rawTokens: string[]): { mods: string[]; ctrl: boolean; alt: boolean; shift: boolean } | null {
  const seen = new Set<string>();
  for (const raw of rawTokens) {
    const norm = raw.trim().toUpperCase().replace(/^CONTROL$/, 'CTRL');
    if (norm === 'CTRL') {
      if (seen.has('Ctrl')) return null;
      seen.add('Ctrl');
    } else if (norm === 'ALT') {
      if (seen.has('Alt')) return null;
      seen.add('Alt');
    } else if (norm === 'SHIFT') {
      if (seen.has('Shift')) return null;
      seen.add('Shift');
    } else {
      return null;
    }
  }
  const mods = MOD_ORDER.filter((m) => seen.has(m));
  return { mods, ctrl: seen.has('Ctrl'), alt: seen.has('Alt'), shift: seen.has('Shift') };
}

function validateComboRules(
  def: ShortcutKeyDef,
  parsedMods: { ctrl: boolean; alt: boolean; shift: boolean },
): string | null {
  if (def.value === 'F4' && (parsedMods.ctrl || parsedMods.alt)) {
    return `${parsedMods.alt ? 'Alt+F4' : 'Ctrl+F4'} 为系统关闭快捷键`;
  }
  if (def.value === 'Tab') {
    if (parsedMods.alt) return 'Alt+Tab / Ctrl+Alt+Tab 为 Windows 窗口切换系统热键';
    if (!(parsedMods.ctrl && parsedMods.shift)) return 'Tab 键需搭配 Ctrl+Shift 组合，避免误触切焦';
    return null;
  }
  if (def.value === 'Space') {
    if (parsedMods.alt && !parsedMods.ctrl && !parsedMods.shift) return 'Alt+Space 为 Windows 窗口菜单系统热键';
    if (!parsedMods.alt && !(parsedMods.ctrl && parsedMods.shift)) {
      return 'Space 键需搭配 Ctrl+Shift 或 Alt+Shift 等组合，避免误触';
    }
    return null;
  }
  if (def.requiresCombo && !parsedMods.alt && !(parsedMods.ctrl && parsedMods.shift)) {
    return '字母/主数字键需搭配 Alt 或 Ctrl+Shift 组合，避免误触打字或复制粘贴';
  }
  return null;
}

function splitShortcutTokens(value: string): string[] {
  const prepared = value.trim().replace(/(^|\+)\s*num\+\s*$/i, '$1NumAdd');
  return prepared.split('+').map((token) => token.trim());
}

/** 统一解析保守白名单快捷键（收起/恢复与展开敌情/Ban 位共用同一套规则）。 */
export function parseShortcut(value: unknown): ParsedShortcut | null {
  if (typeof value !== 'string' || value === '') return null;
  const tokens = splitShortcutTokens(value);
  const keyToken = tokens.pop()!.toUpperCase();
  const def = KEY_BY_TOKEN.get(keyToken);
  if (!def) return null;
  const parsedMods = parseModifierTokens(tokens);
  if (!parsedMods) return null;
  if (validateComboRules(def, parsedMods) !== null) return null;
  const mods = (parsedMods.alt ? 1 : 0) | (parsedMods.ctrl ? 2 : 0) | (parsedMods.shift ? 4 : 0);
  const accelerator = [...parsedMods.mods, def.value].join('+');
  const electronAccelerator = [...parsedMods.mods, def.electronKey ?? def.value].join('+');
  return {
    accelerator,
    electronAccelerator,
    key: def.value,
    code: def.code,
    vk: def.vk,
    mods,
    ctrl: parsedMods.ctrl,
    alt: parsedMods.alt,
    shift: parsedMods.shift,
    group: def.group,
  };
}

export const parseExpandShortcut = parseShortcut;

/** 转换为 Electron `globalShortcut.register` 兼容串（如 `Num0` -> `num0`、`NumAdd` -> `numadd`）。 */
export function toElectronAccelerator(value: string): string {
  if (!value) return '';
  return parseShortcut(value)?.electronAccelerator ?? '';
}

/** 空串表示禁用。遵循统一保守白名单（功能键/符号键/导航键/小键盘可单按；字母/主数字/Tab/Space 需组合修饰键）。 */
export function normalizeCollapseShortcut(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  if (value === '') return '';
  return parseShortcut(value)?.accelerator ?? null;
}

/** 空串表示禁用，默认反引号 `` ` ``。遵循统一保守白名单。 */
export function normalizeExpandShortcut(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  if (value === '') return '';
  return parseShortcut(value)?.accelerator ?? null;
}

/** 返回与固定热键 / 系统键 / 保守规则 / 另一自定义快捷键冲突时的中文提示；合法或禁用时返回 null。 */
export function getShortcutConflictReason(
  value: string,
  role: 'collapse' | 'expand',
  otherShortcut?: string,
): string | null {
  if (value === '') return null;
  const tokens = splitShortcutTokens(value);
  const rawKey = tokens.pop() ?? '';
  const upperKey = rawKey.toUpperCase();
  const parsedMods = parseModifierTokens(tokens);
  if (!parsedMods) return '包含不支持的修饰键或重复修饰键';
  if (upperKey === 'F8') return '与固定热键 F8（打点保存）冲突';
  if (upperKey === 'F9') return '与固定热键 F9（界面编辑）冲突';
  if (upperKey === 'F10') return '与固定热键 F10（全屏顶栏）冲突';
  if (upperKey === 'F12') return 'F12 为系统调试保留键，请更换其他按键';
  if (upperKey === 'ESC' || upperKey === 'ESCAPE') return '与固定热键 Esc（关闭浮层）冲突';
  if (upperKey === 'DELETE' || upperKey === 'DEL' || upperKey === 'BACKSPACE') {
    return '不支持绑定 Delete / Backspace，如需禁用请点击「禁用」';
  }
  const def = KEY_BY_TOKEN.get(upperKey);
  if (!def) return '不支持该按键，请选择功能键、符号键、导航/小键盘键或安全组合键';
  const comboErr = validateComboRules(def, parsedMods);
  if (comboErr) return comboErr;
  const normalized = parseShortcut(value)?.accelerator ?? null;
  if (!normalized) return '不支持的按键组合';
  const normalizedOther = otherShortcut ? parseShortcut(otherShortcut)?.accelerator ?? '' : '';
  if (normalized && normalizedOther && normalized === normalizedOther) {
    return role === 'collapse'
      ? `与「展开敌情 / Ban 位快捷键」（${normalizedOther}）冲突`
      : `与「收起 / 恢复全局快捷键」（${normalizedOther}）冲突`;
  }
  return null;
}

export type ShortcutRecordResult =
  | { status: 'ignore' }
  | { status: 'cancel' }
  | { status: 'ok'; shortcut: string }
  | { status: 'error'; reason: string };

const PURE_MODIFIER_CODES = new Set([
  'ControlLeft', 'ControlRight', 'AltLeft', 'AltRight', 'ShiftLeft', 'ShiftRight', 'MetaLeft', 'MetaRight',
]);
const PURE_MODIFIER_KEYS = new Set(['Control', 'Alt', 'Shift', 'Meta', 'OS']);

/** 点击录键框处理键盘按下事件：仅允许保守白名单键位，拒绝 Win/系统/固定热键及撞键。 */
export function captureShortcutFromKeyboardEvent(
  e: { code?: string; key?: string; ctrlKey?: boolean; altKey?: boolean; shiftKey?: boolean; metaKey?: boolean; repeat?: boolean },
  role: 'collapse' | 'expand',
  otherShortcut?: string,
): ShortcutRecordResult {
  if (e.repeat) return { status: 'ignore' };
  const code = typeof e.code === 'string' ? e.code : '';
  const key = typeof e.key === 'string' ? e.key : '';
  if (PURE_MODIFIER_CODES.has(code) || PURE_MODIFIER_KEYS.has(key)) {
    return { status: 'ignore' };
  }
  const hasMods = Boolean(e.ctrlKey || e.altKey || e.shiftKey || e.metaKey);
  if ((code === 'Escape' || key === 'Escape') && !hasMods) {
    return { status: 'cancel' };
  }
  if (e.metaKey) {
    return { status: 'error', reason: '不支持 Win / Meta 系统修饰键' };
  }
  const mods: string[] = [];
  if (e.ctrlKey) mods.push('Ctrl');
  if (e.altKey) mods.push('Alt');
  if (e.shiftKey) mods.push('Shift');

  let mainToken = '';
  const defByCode = code ? KEY_BY_CODE.get(code) : undefined;
  if (defByCode) {
    mainToken = defByCode.value;
  } else if (code) {
    mainToken = code;
  } else if (key) {
    mainToken = key === ' ' ? 'Space' : key;
  }
  if (!mainToken) return { status: 'error', reason: '未能识别该按键' };
  const raw = mods.length ? `${mods.join('+')}+${mainToken}` : mainToken;
  const conflict = getShortcutConflictReason(raw, role, otherShortcut);
  if (conflict) return { status: 'error', reason: conflict };
  const normalized = parseShortcut(raw)?.accelerator;
  if (!normalized) return { status: 'error', reason: '不支持该按键组合' };
  return { status: 'ok', shortcut: normalized };
}

/** 联合归一化两个可自定义快捷键并阻止二者碰撞。 */
export function resolveOverlayShortcuts(
  rawCollapse: unknown,
  rawExpand: unknown,
  baseCollapse: string,
  baseExpand: string,
): { collapseShortcut: string; expandShortcut: string } {
  const hasRawCollapse = rawCollapse !== undefined;
  const hasRawExpand = rawExpand !== undefined;
  const candCollapse = normalizeCollapseShortcut(rawCollapse);
  const candExpand = normalizeExpandShortcut(rawExpand);
  let collapseShortcut = candCollapse ?? baseCollapse;
  let expandShortcut = candExpand ?? baseExpand;

  const collapseChanged = hasRawCollapse && candCollapse !== null && candCollapse !== baseCollapse;
  const expandChanged = hasRawExpand && candExpand !== null && candExpand !== baseExpand;
  if (collapseShortcut && expandShortcut && collapseShortcut === expandShortcut) {
    if ((hasRawExpand && !hasRawCollapse) || (expandChanged && !collapseChanged)) {
      expandShortcut = baseExpand !== collapseShortcut ? baseExpand : DEFAULT_EXPAND_SHORTCUT;
    } else if ((hasRawCollapse && !hasRawExpand) || (collapseChanged && !expandChanged)) {
      collapseShortcut = baseCollapse !== expandShortcut ? baseCollapse : DEFAULT_COLLAPSE_SHORTCUT;
    } else {
      expandShortcut = collapseShortcut === DEFAULT_EXPAND_SHORTCUT ? '' : DEFAULT_EXPAND_SHORTCUT;
    }
    if (collapseShortcut && expandShortcut && collapseShortcut === expandShortcut) {
      expandShortcut = collapseShortcut === DEFAULT_EXPAND_SHORTCUT ? '' : DEFAULT_EXPAND_SHORTCUT;
    }
  }
  return { collapseShortcut, expandShortcut };
}

/** 紧凑快捷键展示文案（用于窄悬浮按钮、胶囊和外侧窄栏，完整组合保留在 title）。 */
export function formatShortcutCompact(value: string): string {
  if (!value) return '';
  const parts = value.split('+');
  const key = parts.pop() ?? '';
  const prettyKey =
    key === 'NumAdd' ? 'Num+'
      : key === 'NumSub' ? 'Num-'
        : key === 'NumMult' ? 'Num*'
          : key === 'NumDiv' ? 'Num/'
            : key === 'NumDec' ? 'Num.'
              : key;
  const fullPretty = [...parts, prettyKey].join('+');
  if (fullPretty.length <= 10) return fullPretty;
  const shortKey =
    prettyKey === 'PageUp' ? 'PgUp'
      : prettyKey === 'PageDown' ? 'PgDn'
        : prettyKey === 'Insert' ? 'Ins'
          : prettyKey === 'Space' ? 'Spc'
            : prettyKey;
  const shortMods = parts.map((m) => (m === 'Ctrl' ? 'C' : m === 'Alt' ? 'A' : m === 'Shift' ? 'S' : m));
  return [...shortMods, shortKey].join('+');
}

/** 编码收起快捷键为旧版 Win32 fg-active.flag 第二行 F 键十进制编号（仅 F1–F7/F11 非零，其余返回 0）。 */
export function encodeLegacyCollapseBinding(accelerator: string): number {
  const parsed = parseShortcut(accelerator);
  if (!parsed || parsed.group !== 'fn') return 0;
  const fNum = Number(parsed.key.slice(1));
  return parsed.mods * 100 + fNum;
}

/** 编码任意保守白名单快捷键为统一 Win32 VK 绑定编号：(mods << 8) | vk（0 = 禁用）。 */
export function encodeVkBinding(accelerator: string): number {
  const parsed = parseShortcut(accelerator);
  if (!parsed) return 0;
  return (parsed.mods << 8) | parsed.vk;
}

/** ak-cap 0.4.4（v2 协议，无 hotkeyVk 能力位）仅支持符号/功能/导航/字母数字展开键，不支持小键盘、Tab、Space。 */
export function isLegacyExpandSupported(accelerator: string): boolean {
  if (accelerator === '') return true;
  const parsed = parseShortcut(accelerator);
  return Boolean(
    parsed &&
    (parsed.group === 'symbol' || parsed.group === 'fn' || parsed.group === 'nav' || parsed.group === 'alnum'),
  );
}

/** 兼容导出：默认指向旧版十进制 F 键编码（完整 VK 编码请使用 encodeVkBinding）。 */
export const encodeCollapseBinding = encodeLegacyCollapseBinding;
export const encodeExpandBinding = encodeVkBinding;

function formatVkField(binding: number): string {
  if (!binding) return '000';
  const mods = (binding >> 8) & 0x7;
  const vk = binding & 0xff;
  return `${mods}${vk.toString(16).toUpperCase().padStart(2, '0')}`;
}

/**
 * 编码 fg-active.flag：
 * - protocol === 'v3'（ak-cap >= 0.4.5，支持全保守白名单 VK 的收起与展开双键）：
 *   - 固定 10 字节："2\n" + C_XHH + "\n" + E_XHH + "\n"（X 为 MOD_* 0..7，HH 为两位大写十六进制 VK，000=禁用）
 * - 未传 expandAccelerator（兼容旧版 ak-cap <= 0.4.3）：
 *   - collapse=0 -> "1\n"（2 字节）；F 键 -> "1\nMMM\n"（6 字节）
 * - 传入 expandAccelerator 且非 v3（兼容 ak-cap 0.4.4）：
 *   - 固定 10 字节："1\n" + MMM + "\n" + XHH + "\n"
 */
export function encodeForegroundFlag(
  collapseAccelerator = DEFAULT_COLLAPSE_SHORTCUT,
  expandAccelerator?: string,
  opts?: { v3?: boolean },
): { flag: string; collapseBinding: number; expandBinding: number } {
  if (opts?.v3) {
    const collapseBinding = encodeVkBinding(collapseAccelerator);
    let expandBinding = encodeVkBinding(expandAccelerator ?? DEFAULT_EXPAND_SHORTCUT);
    if (collapseBinding && expandBinding && collapseBinding === expandBinding) {
      expandBinding = 0;
    }
    const flag = `2\n${formatVkField(collapseBinding)}\n${formatVkField(expandBinding)}\n`;
    return { flag, collapseBinding, expandBinding };
  }

  const collapseBinding = encodeLegacyCollapseBinding(collapseAccelerator);
  if (expandAccelerator === undefined) {
    const flag = collapseBinding ? `1\n${String(collapseBinding).padStart(3, '0')}\n` : '1\n';
    return { flag, collapseBinding, expandBinding: 0 };
  }
  let expandBinding = encodeVkBinding(expandAccelerator);
  if (collapseBinding && expandBinding) {
    const collapseMods = Math.floor(collapseBinding / 100);
    const collapseVk = 0x70 + (collapseBinding % 100) - 1;
    const expandMods = expandBinding >> 8;
    const expandVk = expandBinding & 0xff;
    if (collapseMods === expandMods && collapseVk === expandVk) expandBinding = 0;
  }
  const cField = String(collapseBinding).padStart(3, '0');
  const eField = formatVkField(expandBinding);
  return { flag: `1\n${cField}\n${eField}\n`, collapseBinding, expandBinding };
}

/** 渲染端本地 KeyboardEvent 匹配辅助（严格匹配修饰键与物理 code / 字符 key）。 */
export function matchesShortcutEvent(
  e: { code?: string; key?: string; ctrlKey?: boolean; altKey?: boolean; shiftKey?: boolean; metaKey?: boolean; repeat?: boolean },
  accelerator: string,
): boolean {
  if (!accelerator || e.repeat) return false;
  const parsed = parseShortcut(accelerator);
  if (!parsed) return false;
  if (Boolean(e.ctrlKey) !== parsed.ctrl) return false;
  if (Boolean(e.altKey) !== parsed.alt) return false;
  if (Boolean(e.shiftKey) !== parsed.shift) return false;
  if (Boolean(e.metaKey)) return false;
  if (e.code) return e.code === parsed.code;
  if (typeof e.key === 'string') {
    if (parsed.key === 'Space') return e.key === ' ' || e.key === 'Spacebar';
    return parsed.group === 'alnum' ? e.key.toUpperCase() === parsed.key : e.key === parsed.key;
  }
  return false;
}

export function splitShortcutParts(value: string): { modifier: string; key: string } {
  if (!value) return { modifier: '', key: '' };
  const parts = value.split('+');
  const key = parts.pop() ?? '';
  return { modifier: parts.join('+'), key };
}
