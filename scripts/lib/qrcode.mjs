/**
 * 零依赖 ISO/IEC 18004 QR Code 编码器（Byte Mode, ECC Level L, Version 1..15，最高支持 520 UTF-8 字节）。
 *
 * 用于 CLI 扫码登录场景（在终端打印高对比度 Unicode 半块二维码，或输出矢量 SVG 本地页面），
 * 避免把含登录 token 的二维码链接发往任何第三方在线生成服务。
 */

// ISO/IEC 18004 Table 9 — ECC Level L (Version 1..15)
// [ecPerBlock, g1Blocks, g1DataCodewords, g2Blocks, g2DataCodewords]
const VERSION_L_SPECS = [
  null,
  [7, 1, 19, 0, 0],   // V1  (21x21)
  [10, 1, 34, 0, 0],  // V2  (25x25)
  [15, 1, 55, 0, 0],  // V3  (29x29)
  [20, 1, 80, 0, 0],  // V4  (33x33)
  [26, 1, 108, 0, 0], // V5  (37x37)
  [18, 2, 68, 0, 0],  // V6  (41x41)
  [20, 2, 78, 0, 0],  // V7  (45x45)
  [24, 2, 97, 0, 0],  // V8  (49x49)
  [30, 2, 116, 0, 0], // V9  (53x53)
  [18, 2, 68, 2, 69], // V10 (57x57)
  [20, 4, 81, 0, 0],  // V11 (61x61)
  [24, 2, 92, 2, 93], // V12 (65x65)
  [26, 4, 107, 0, 0], // V13 (69x69)
  [30, 3, 115, 1, 116], // V14 (73x73)
  [22, 5, 87, 1, 88], // V15 (77x77)
];

const ALIGNMENT_POSITIONS = [
  null,
  [],
  [6, 18],
  [6, 22],
  [6, 26],
  [6, 30],
  [6, 34],
  [6, 22, 38],
  [6, 24, 42],
  [6, 26, 46],
  [6, 28, 50],
  [6, 30, 54],
  [6, 32, 58],
  [6, 34, 62],
  [6, 26, 46, 66],
  [6, 26, 48, 70],
];

// GF(256) with primitive polynomial x^8 + x^4 + x^3 + x^2 + 1 (0x11d)
const GF_EXP = new Uint8Array(512);
const GF_LOG = new Uint8Array(256);
(() => {
  let x = 1;
  for (let i = 0; i < 255; i++) {
    GF_EXP[i] = x;
    GF_LOG[x] = i;
    x <<= 1;
    if (x & 0x100) x ^= 0x11d;
  }
  for (let i = 255; i < 512; i++) GF_EXP[i] = GF_EXP[i - 255];
})();

function gfMul(a, b) {
  if (a === 0 || b === 0) return 0;
  return GF_EXP[GF_LOG[a] + GF_LOG[b]];
}

function rsGeneratorPoly(degree) {
  let poly = new Uint8Array([1]);
  for (let i = 0; i < degree; i++) {
    const next = new Uint8Array(poly.length + 1);
    const factor = GF_EXP[i];
    for (let j = 0; j < poly.length; j++) {
      next[j] ^= poly[j];
      next[j + 1] ^= gfMul(poly[j], factor);
    }
    poly = next;
  }
  return poly;
}

function rsComputeEcc(data, ecLen) {
  const gen = rsGeneratorPoly(ecLen);
  const rem = new Uint8Array(ecLen);
  for (let i = 0; i < data.length; i++) {
    const factor = data[i] ^ rem[0];
    rem.copyWithin(0, 1);
    rem[ecLen - 1] = 0;
    if (factor !== 0) {
      for (let j = 0; j < ecLen; j++) {
        rem[j] ^= gfMul(gen[j + 1], factor);
      }
    }
  }
  return rem;
}

function chooseVersion(byteLen) {
  for (let ver = 1; ver < VERSION_L_SPECS.length; ver++) {
    const [, g1b, g1d, g2b, g2d] = VERSION_L_SPECS[ver];
    const totalDataBytes = g1b * g1d + g2b * g2d;
    const countBits = ver <= 9 ? 8 : 16;
    const headerBits = 4 + countBits;
    const capacityBytes = Math.floor((totalDataBytes * 8 - headerBits) / 8);
    if (byteLen <= capacityBytes) return ver;
  }
  throw new Error(`QR 内容过长（${byteLen} 字节），超过 Version 15 Level L 上限`);
}

function encodeDataCodewords(bytes, version) {
  const [, g1b, g1d, g2b, g2d] = VERSION_L_SPECS[version];
  const totalDataBytes = g1b * g1d + g2b * g2d;
  const totalDataBits = totalDataBytes * 8;

  const bits = [];
  const pushBits = (val, len) => {
    for (let i = len - 1; i >= 0; i--) bits.push((val >>> i) & 1);
  };

  // Mode indicator: 0100 = Byte
  pushBits(0b0100, 4);
  pushBits(bytes.length, version <= 9 ? 8 : 16);
  for (const b of bytes) pushBits(b, 8);

  // Terminator (up to 4 zero bits)
  const termLen = Math.min(4, totalDataBits - bits.length);
  for (let i = 0; i < termLen; i++) bits.push(0);
  // Pad to byte boundary
  while (bits.length % 8 !== 0) bits.push(0);

  const out = new Uint8Array(totalDataBytes);
  let byteIdx = 0;
  for (let i = 0; i < bits.length; i += 8) {
    let v = 0;
    for (let k = 0; k < 8; k++) v = (v << 1) | bits[i + k];
    out[byteIdx++] = v;
  }
  const padBytes = [0xec, 0x11];
  let padIdx = 0;
  while (byteIdx < totalDataBytes) {
    out[byteIdx++] = padBytes[padIdx & 1];
    padIdx += 1;
  }
  return out;
}

function interleaveBlocks(dataCodewords, version) {
  const [ecPerBlock, g1b, g1d, g2b, g2d] = VERSION_L_SPECS[version];
  const dataBlocks = [];
  const ecBlocks = [];
  let offset = 0;

  for (let i = 0; i < g1b; i++) {
    const blk = dataCodewords.subarray(offset, offset + g1d);
    offset += g1d;
    dataBlocks.push(blk);
    ecBlocks.push(rsComputeEcc(blk, ecPerBlock));
  }
  for (let i = 0; i < g2b; i++) {
    const blk = dataCodewords.subarray(offset, offset + g2d);
    offset += g2d;
    dataBlocks.push(blk);
    ecBlocks.push(rsComputeEcc(blk, ecPerBlock));
  }

  const out = [];
  const maxDataLen = Math.max(g1d, g2d);
  for (let i = 0; i < maxDataLen; i++) {
    for (const blk of dataBlocks) {
      if (i < blk.length) out.push(blk[i]);
    }
  }
  for (let i = 0; i < ecPerBlock; i++) {
    for (const blk of ecBlocks) {
      out.push(blk[i]);
    }
  }
  return Uint8Array.from(out);
}

function computeFormatBits(maskPattern) {
  // ECC Level L = 01
  const data = (0b01 << 3) | (maskPattern & 0b111);
  let rem = data << 10;
  for (let i = 14; i >= 10; i--) {
    if ((rem >>> i) & 1) rem ^= 0x537 << (i - 10);
  }
  return ((data << 10) | rem) ^ 0x5412;
}

function computeVersionBits(version) {
  let rem = version << 12;
  for (let i = 17; i >= 12; i--) {
    if ((rem >>> i) & 1) rem ^= 0x1f25 << (i - 12);
  }
  return (version << 12) | rem;
}

function buildFunctionMatrix(version) {
  const size = version * 4 + 17;
  const modules = Array.from({ length: size }, () => new Uint8Array(size));
  const isFunc = Array.from({ length: size }, () => new Uint8Array(size));

  const setFunc = (r, c, dark) => {
    if (r < 0 || c < 0 || r >= size || c >= size) return;
    modules[r][c] = dark ? 1 : 0;
    isFunc[r][c] = 1;
  };

  // Finder patterns + 1-module white separator
  const drawFinder = (tr, tc) => {
    for (let dr = -1; dr <= 7; dr++) {
      for (let dc = -1; dc <= 7; dc++) {
        const r = tr + dr;
        const c = tc + dc;
        if (r < 0 || c < 0 || r >= size || c >= size) continue;
        const inOuter = dr >= 0 && dr <= 6 && dc >= 0 && dc <= 6;
        const onBorder = dr === 0 || dr === 6 || dc === 0 || dc === 6;
        const inCore = dr >= 2 && dr <= 4 && dc >= 2 && dc <= 4;
        setFunc(r, c, inOuter && (onBorder || inCore));
      }
    }
  };
  drawFinder(0, 0);
  drawFinder(0, size - 7);
  drawFinder(size - 7, 0);

  // Timing patterns
  for (let i = 8; i < size - 8; i++) {
    if (!isFunc[6][i]) setFunc(6, i, i % 2 === 0);
    if (!isFunc[i][6]) setFunc(i, 6, i % 2 === 0);
  }

  // Alignment patterns (skip only the 3 corners overlapping finder patterns, never skip timing-line centers)
  const pos = ALIGNMENT_POSITIONS[version];
  const lastIdx = pos.length - 1;
  for (let ri = 0; ri < pos.length; ri++) {
    for (let ci = 0; ci < pos.length; ci++) {
      if ((ri === 0 && ci === 0) || (ri === 0 && ci === lastIdx) || (ri === lastIdx && ci === 0)) {
        continue;
      }
      const r = pos[ri];
      const c = pos[ci];
      for (let dr = -2; dr <= 2; dr++) {
        for (let dc = -2; dc <= 2; dc++) {
          const dist = Math.max(Math.abs(dr), Math.abs(dc));
          setFunc(r + dr, c + dc, dist !== 1);
        }
      }
    }
  }

  // Reserve format info areas + fixed dark module
  for (let i = 0; i <= 8; i++) {
    if (!isFunc[8][i]) setFunc(8, i, false);
    if (!isFunc[i][8]) setFunc(i, 8, false);
  }
  for (let i = 0; i < 8; i++) {
    setFunc(8, size - 1 - i, false);
  }
  for (let i = 0; i < 7; i++) {
    setFunc(size - 1 - i, 8, false);
  }
  setFunc(size - 8, 8, true);

  // Version info areas (Version >= 7)
  if (version >= 7) {
    const vBits = computeVersionBits(version);
    for (let i = 0; i < 18; i++) {
      const bit = ((vBits >>> i) & 1) === 1;
      const a = Math.floor(i / 3);
      const b = size - 11 + (i % 3);
      setFunc(a, b, bit);
      setFunc(b, a, bit);
    }
  }

  return { size, modules, isFunc };
}

function drawCodewords(modules, isFunc, codewords) {
  const size = modules.length;
  let bitIdx = 0;
  const totalBits = codewords.length * 8;
  let upward = true;

  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    for (let step = 0; step < size; step++) {
      const r = upward ? size - 1 - step : step;
      for (let dx = 0; dx < 2; dx++) {
        const c = right - dx;
        if (isFunc[r][c]) continue;
        let bit = 0;
        if (bitIdx < totalBits) {
          bit = (codewords[bitIdx >>> 3] >>> (7 - (bitIdx & 7))) & 1;
          bitIdx += 1;
        }
        modules[r][c] = bit;
      }
    }
    upward = !upward;
  }
}

function maskBit(mask, r, c) {
  switch (mask) {
    case 0: return (r + c) % 2 === 0;
    case 1: return r % 2 === 0;
    case 2: return c % 3 === 0;
    case 3: return (r + c) % 3 === 0;
    case 4: return (Math.floor(r / 2) + Math.floor(c / 3)) % 2 === 0;
    case 5: return ((r * c) % 2) + ((r * c) % 3) === 0;
    case 6: return (((r * c) % 2) + ((r * c) % 3)) % 2 === 0;
    case 7: return (((r + c) % 2) + ((r * c) % 3)) % 2 === 0;
    default: return false;
  }
}

function applyMaskAndFormat(baseModules, isFunc, mask) {
  const size = baseModules.length;
  const mat = baseModules.map((row) => Uint8Array.from(row));
  for (let r = 0; r < size; r++) {
    for (let c = 0; c < size; c++) {
      if (!isFunc[r][c] && maskBit(mask, r, c)) {
        mat[r][c] ^= 1;
      }
    }
  }

  const fmt = computeFormatBits(mask);
  const bitAt = (i) => (fmt >>> i) & 1;

  // Around top-left finder
  for (let i = 0; i <= 5; i++) mat[8][i] = bitAt(14 - i);
  mat[8][7] = bitAt(8);
  mat[8][8] = bitAt(7);
  mat[7][8] = bitAt(6);
  for (let i = 0; i <= 5; i++) mat[5 - i][8] = bitAt(5 - i);

  // Top-right & bottom-left copies
  for (let i = 0; i <= 7; i++) mat[8][size - 1 - i] = bitAt(i);
  for (let i = 0; i <= 6; i++) mat[size - 1 - i][8] = bitAt(14 - i);

  return mat;
}

function scorePenalty(mat) {
  const size = mat.length;
  let penalty = 0;

  // Rule 1: 5+ consecutive same-color modules in row/col
  const evalRun = (get) => {
    for (let i = 0; i < size; i++) {
      let prev = get(i, 0);
      let run = 1;
      for (let j = 1; j < size; j++) {
        const cur = get(i, j);
        if (cur === prev) {
          run += 1;
          if (run === 5) penalty += 3;
          else if (run > 5) penalty += 1;
        } else {
          prev = cur;
          run = 1;
        }
      }
    }
  };
  evalRun((r, c) => mat[r][c]);
  evalRun((c, r) => mat[r][c]);

  // Rule 2: 2x2 blocks
  for (let r = 0; r < size - 1; r++) {
    for (let c = 0; c < size - 1; c++) {
      const v = mat[r][c];
      if (v === mat[r][c + 1] && v === mat[r + 1][c] && v === mat[r + 1][c + 1]) {
        penalty += 3;
      }
    }
  }

  // Rule 3: finder-like 1:1:3:1:1 patterns with 4 light modules on either side
  const checkPattern = (arr) => {
    for (let i = 0; i <= size - 11; i++) {
      const p1 =
        arr[i] === 1 && arr[i + 1] === 0 && arr[i + 2] === 1 && arr[i + 3] === 1 && arr[i + 4] === 1 &&
        arr[i + 5] === 0 && arr[i + 6] === 1 && arr[i + 7] === 0 && arr[i + 8] === 0 && arr[i + 9] === 0 && arr[i + 10] === 0;
      const p2 =
        arr[i] === 0 && arr[i + 1] === 0 && arr[i + 2] === 0 && arr[i + 3] === 0 && arr[i + 4] === 1 &&
        arr[i + 5] === 0 && arr[i + 6] === 1 && arr[i + 7] === 1 && arr[i + 8] === 1 && arr[i + 9] === 0 && arr[i + 10] === 1;
      if (p1 || p2) penalty += 40;
    }
  };
  const colBuf = new Uint8Array(size);
  for (let r = 0; r < size; r++) checkPattern(mat[r]);
  for (let c = 0; c < size; c++) {
    for (let r = 0; r < size; r++) colBuf[r] = mat[r][c];
    checkPattern(colBuf);
  }

  // Rule 4: dark/light balance
  let dark = 0;
  for (let r = 0; r < size; r++) {
    for (let c = 0; c < size; c++) dark += mat[r][c];
  }
  const pct = (dark * 100) / (size * size);
  const k = Math.floor(Math.abs(pct - 50) / 5);
  penalty += k * 10;

  return penalty;
}

export function encodeQr(text) {
  const bytes = Buffer.from(String(text || ''), 'utf8');
  const version = chooseVersion(bytes.length);
  const dataCodewords = encodeDataCodewords(bytes, version);
  const allCodewords = interleaveBlocks(dataCodewords, version);
  const { size, modules, isFunc } = buildFunctionMatrix(version);
  drawCodewords(modules, isFunc, allCodewords);

  let bestMask = 0;
  let bestPenalty = Number.POSITIVE_INFINITY;
  let bestMatrix = null;
  for (let mask = 0; mask < 8; mask++) {
    const candidate = applyMaskAndFormat(modules, isFunc, mask);
    const p = scorePenalty(candidate);
    if (p < bestPenalty) {
      bestPenalty = p;
      bestMask = mask;
      bestMatrix = candidate;
    }
  }

  return {
    version,
    mask: bestMask,
    size,
    modules: bestMatrix.map((row) => Array.from(row, (v) => v === 1)),
  };
}

/**
 * 渲染紧凑型 Unicode 半块终端二维码（适合深色背景终端；自动反色使白底黑码高对比度）。
 */
export function renderQrTerminal(qr, { quietZone = 2, invert = true } = {}) {
  const { size, modules } = qr;
  const total = size + quietZone * 2;
  const isDark = (r, c) => {
    const mr = r - quietZone;
    const mc = c - quietZone;
    const bit = mr >= 0 && mc >= 0 && mr < size && mc < size ? modules[mr][mc] : false;
    // 在深色终端上，用亮色块表示“白底”、空白表示“黑码”对比度最高（invert=true）
    return invert ? !bit : bit;
  };
  const lines = [];
  for (let r = 0; r < total; r += 2) {
    let line = '';
    for (let c = 0; c < total; c++) {
      const top = isDark(r, c);
      const bot = r + 1 < total ? isDark(r + 1, c) : invert;
      if (top && bot) line += '█';
      else if (top && !bot) line += '▀';
      else if (!top && bot) line += '▄';
      else line += ' ';
    }
    lines.push(line);
  }
  return lines.join('\n');
}

/**
 * 渲染纯矢量 SVG 二维码（无外部依赖，适合本地临时 HTML 弹窗扫描）。
 */
export function renderQrSvg(qr, { quietZone = 4, modulePx = 6 } = {}) {
  const { size, modules } = qr;
  const total = size + quietZone * 2;
  const dim = total * modulePx;
  const rects = [];
  for (let r = 0; r < size; r++) {
    for (let c = 0; c < size; c++) {
      if (modules[r][c]) {
        rects.push(`M${(c + quietZone) * modulePx},${(r + quietZone) * modulePx}h${modulePx}v${modulePx}h-${modulePx}z`);
      }
    }
  }
  return [
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${dim} ${dim}" width="${dim}" height="${dim}" shape-rendering="crispEdges">`,
    `<rect width="100%" height="100%" fill="#ffffff"/>`,
    `<path d="${rects.join('')}" fill="#000000"/>`,
    `</svg>`,
  ].join('');
}
