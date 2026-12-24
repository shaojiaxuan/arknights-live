/**
 * 攻略中心草稿 + 高清套图（1080×1440 PNG）与文案导出器。
 */
import type { BrowserWindow, BrowserWindowConstructorOptions } from 'electron';
import * as fs from 'node:fs';
import * as path from 'node:path';

export interface ExportCardInput {
  filename: string;
  html: string;
}

export interface ExportGuidePayload {
  recordName: string;
  markdown: string;
  xhsText?: string;
  plan: unknown;
  cards: ExportCardInput[];
  outDir?: string;
}

export interface ExportGuideResult {
  outDir: string;
  files: string[];
  cardCount: number;
}

function safeSegment(name: string): string {
  return String(name || 'guide')
    .replace(/[<>:"/\\|?*\x00-\x1f]/g, '_')
    .replace(/\.+$/g, '')
    .trim()
    .slice(0, 80) || 'guide';
}

function stampNow(): string {
  const d = new Date();
  const p = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}_${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
}

export class GuideService {
  constructor(private options: {
    create: (options: BrowserWindowConstructorOptions) => BrowserWindow;
    exportHost: string;
    draftsDir: string;
    exportsDir: string;
  }) {}

  loadDraft(recordName: string): unknown {
    const file = path.join(this.options.draftsDir, `${safeSegment(recordName)}.json`);
    if (!fs.existsSync(file)) return null;
    try {
      return JSON.parse(fs.readFileSync(file, 'utf8'));
    } catch {
      return null;
    }
  }

  saveDraft(recordName: string, draft: unknown): string {
    fs.mkdirSync(this.options.draftsDir, { recursive: true });
    const file = path.join(this.options.draftsDir, `${safeSegment(recordName)}.json`);
    fs.writeFileSync(file, JSON.stringify(draft, null, 2) + '\n', 'utf8');
    return file;
  }

  /**
   * 离屏高分渲染每张 3:4 卡片（逻辑 540×720 经 2× 渲染输出真实 1080×1440 PNG），
   * 同步写出 攻略文案.md 与供后续视频管线复用的 guide-plan.json。
   */
  async exportGuide(payload: ExportGuidePayload): Promise<ExportGuideResult> {
    const baseName = safeSegment(payload.recordName);
    const outDir = payload.outDir
      ? path.resolve(payload.outDir)
      : path.join(this.options.exportsDir, `${baseName}_${stampNow()}`);
    fs.mkdirSync(outDir, { recursive: true });

    const files: string[] = [];
    const cards = Array.isArray(payload.cards) ? payload.cards : [];
    if (cards.length) {
      // 使用逻辑 540×720 窗口 + CDP deviceScaleFactor: 2 输出精确 1080×1440 高清 PNG，
      // 避免 Windows 按屏幕高度裁切 1440px 窗口，并消除系统 DPI 缩放差异。
      const hostWin = this.options.create({
        width: 540,
        height: 720,
        show: false,
        useContentSize: true,
        frame: false,
        backgroundColor: '#faf7f0',
        webPreferences: {
          offscreen: true,
          contextIsolation: true,
          nodeIntegration: false,
        },
      });
      const dbg = hostWin.webContents.debugger;
      let attached = false;
      try {
        await hostWin.loadFile(this.options.exportHost);
        dbg.attach('1.3');
        attached = true;
        await dbg.sendCommand('Emulation.setDeviceMetricsOverride', {
          width: 540,
          height: 720,
          deviceScaleFactor: 2,
          mobile: false,
        });
        for (let i = 0; i < cards.length; i++) {
          const card = cards[i];
          const fname = safeSegment(card.filename.replace(/\.png$/i, '')) + '.png';
          await hostWin.webContents.executeJavaScript(
            `(async (html) => {
              const mount = document.getElementById('mount');
              mount.innerHTML = html;
              if (document.fonts && document.fonts.ready) await document.fonts.ready;
              const imgs = [...mount.querySelectorAll('img')];
              await Promise.all(imgs.map((img) => {
                if (img.complete && img.naturalWidth > 0) return img.decode().catch(() => {});
                return new Promise((res) => {
                  const done = () => res();
                  img.addEventListener('load', () => img.decode().catch(() => {}).finally(done), { once: true });
                  img.addEventListener('error', done, { once: true });
                  setTimeout(done, 1500);
                });
              }));
              await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
            })(${JSON.stringify(card.html)})`,
          );
          await new Promise((r) => setTimeout(r, 40));
          const shot = await dbg.sendCommand('Page.captureScreenshot', {
            format: 'png',
            fromSurface: true,
            clip: { x: 0, y: 0, width: 540, height: 720, scale: 1 },
          }) as { data: string };
          const fullPath = path.join(outDir, fname);
          fs.writeFileSync(fullPath, Buffer.from(shot.data, 'base64'));
          files.push(fullPath);
        }
      } finally {
        if (attached) {
          try { dbg.detach(); } catch { /* ignore */ }
        }
        if (!hostWin.isDestroyed()) hostWin.destroy();
      }
    }

    if (typeof payload.xhsText === 'string' && payload.xhsText.trim()) {
      const xhsPath = path.join(outDir, '小红书文案.txt');
      fs.writeFileSync(xhsPath, payload.xhsText, 'utf8');
      files.push(xhsPath);
    }
    if (typeof payload.markdown === 'string') {
      const mdPath = path.join(outDir, '攻略文案.md');
      fs.writeFileSync(mdPath, payload.markdown, 'utf8');
      files.push(mdPath);
    }
    if (payload.plan != null) {
      const planPath = path.join(outDir, 'guide-plan.json');
      fs.writeFileSync(planPath, JSON.stringify(payload.plan, null, 2) + '\n', 'utf8');
      files.push(planPath);
    }
    return { outDir, files, cardCount: cards.length };
  }
}
