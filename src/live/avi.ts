/** OpenDML MJPEG AVI。一个文件内按约 1 GiB 分 RIFF 段，首段保留传统 idx1。 */
import * as fs from 'node:fs';

function u32(v: number): Buffer {
  const b = Buffer.alloc(4);
  b.writeUInt32LE(v, 0);
  return b;
}

function u64(v: number): Buffer {
  const b = Buffer.alloc(8);
  b.writeBigUInt64LE(BigInt(v));
  return b;
}

function fourcc(s: string): Buffer {
  return Buffer.from(s, 'latin1');
}

function chunk(id: string, body: Buffer): Buffer {
  const pad = body.length % 2;
  const head = Buffer.concat([fourcc(id), u32(body.length)]);
  return pad ? Buffer.concat([head, body, Buffer.alloc(1)]) : Buffer.concat([head, body]);
}

/** LIST 的 size 字段包含 'movi'/'hdrl' 这四个字节 */
function list(type: string, body: Buffer): Buffer {
  const inner = Buffer.concat([fourcc(type), body]);
  return Buffer.concat([fourcc('LIST'), u32(inner.length), inner]);
}

export interface AviOptions {
  file: string;
  width: number;
  height: number;
  fps: number;
}

const MAX_SEGMENTS = 2048;
const SEGMENT_BYTES = 1024 ** 3;

export class MjpegAvi {
  private riffStart = 0;
  private segments = 0;
  private total = 0;
  private superAt = 0;
  private dmlhAt = 0;
  private fd: number;
  private readonly width: number;
  private readonly height: number;
  private readonly fps: number;
  private frames: Array<{ off: number; size: number }> = [];
  private moviStart = 0;   // 'movi' 四字节所在偏移
  private moviSizeAt = 0;  // 待回填的 LIST 长度字段位置
  private pos = 0;
  private closed = false;

  constructor(opts: AviOptions) {
    this.width = opts.width;
    this.height = opts.height;
    this.fps = Math.max(1, Math.round(opts.fps));
    this.fd = fs.openSync(opts.file, 'w');
    this.writeHeader();
  }

  private patch(at: number, buf: Buffer): void {
    for (let done = 0; done < buf.length;) {
      const n = fs.writeSync(this.fd, buf, done, buf.length - done, at + done);
      if (!n) throw new Error('AVI 写入失败');
      done += n;
    }
  }

  private write(buf: Buffer): void {
    this.patch(this.pos, buf);
    this.pos += buf.length;
  }

  private writeHeader(): void {
    const avih = Buffer.alloc(56);
    avih.writeUInt32LE(Math.round(1e6 / this.fps), 0);  // dwMicroSecPerFrame
    avih.writeUInt32LE(0, 4);                            // dwMaxBytesPerSec（未知，先 0）
    avih.writeUInt32LE(0, 8);                            // dwPaddingGranularity
    avih.writeUInt32LE(0x10, 12);                        // dwFlags = AVIF_HASINDEX
    avih.writeUInt32LE(0, 16);                           // dwTotalFrames（回填）
    avih.writeUInt32LE(0, 20);                           // dwInitialFrames
    avih.writeUInt32LE(1, 24);                           // dwStreams
    avih.writeUInt32LE(this.width * this.height * 3, 28); // dwSuggestedBufferSize
    avih.writeUInt32LE(this.width, 32);
    avih.writeUInt32LE(this.height, 36);
    // 40..55 dwReserved[4]

    const strh = Buffer.alloc(56);
    fourcc('vids').copy(strh, 0);
    fourcc('MJPG').copy(strh, 4);
    strh.writeUInt32LE(0, 8);            // dwFlags
    strh.writeUInt16LE(0, 12);           // wPriority
    strh.writeUInt16LE(0, 14);           // wLanguage
    strh.writeUInt32LE(0, 16);           // dwInitialFrames
    strh.writeUInt32LE(1, 20);           // dwScale
    strh.writeUInt32LE(this.fps, 24);    // dwRate
    strh.writeUInt32LE(0, 28);           // dwStart
    strh.writeUInt32LE(0, 32);           // dwLength（回填）
    strh.writeUInt32LE(this.width * this.height * 3, 36);
    strh.writeUInt32LE(0xffffffff, 40);  // dwQuality = -1（默认）
    strh.writeUInt32LE(0, 44);           // dwSampleSize
    strh.writeInt16LE(0, 48);            // rcFrame.left
    strh.writeInt16LE(0, 50);
    strh.writeInt16LE(this.width, 52);
    strh.writeInt16LE(this.height, 54);

    const strf = Buffer.alloc(40);
    strf.writeUInt32LE(40, 0);           // biSize
    strf.writeInt32LE(this.width, 4);
    strf.writeInt32LE(this.height, 8);   // 正数 = 自上而下
    strf.writeUInt16LE(1, 12);           // biPlanes
    strf.writeUInt16LE(24, 14);          // biBitCount
    fourcc('MJPG').copy(strf, 16);       // biCompression
    strf.writeUInt32LE(this.width * this.height * 3, 20);

    // indx 的每一项指向一个 ix00，段内偏移用 32 位，跨段地址用 64 位。
    const superIndex = Buffer.alloc(24 + MAX_SEGMENTS * 16);
    superIndex.writeUInt16LE(4);
    superIndex.write('00dc', 8);
    const stream = Buffer.concat([chunk('strh', strh), chunk('strf', strf)]);
    const main = chunk('avih', avih);
    const hdrl = list('hdrl', Buffer.concat([
      main, list('strl', Buffer.concat([stream, chunk('indx', superIndex)])),
      list('odml', chunk('dmlh', Buffer.alloc(248))),
    ]));
    this.write(fourcc('RIFF'));
    this.write(u32(0));
    this.write(fourcc('AVI '));
    this.superAt = this.pos + 12 + main.length + 12 + stream.length + 8;
    this.dmlhAt = this.pos + hdrl.length - 248;
    this.write(hdrl);
    this.beginMovie();
  }

  private beginMovie(): void {
    this.moviSizeAt = this.pos + 4;
    this.write(fourcc('LIST'));
    this.write(u32(0));
    this.moviStart = this.pos;
    this.write(fourcc('movi'));
  }

  private finishSegment(): void {
    const count = this.frames.length;
    const ixAt = this.pos;
    const ix = Buffer.alloc(24 + count * 8);
    ix.writeUInt16LE(2);
    ix[3] = 1; // AVI_INDEX_OF_CHUNKS
    ix.writeUInt32LE(count, 4);
    ix.write('00dc', 8);
    ix.writeBigUInt64LE(BigInt(this.moviStart), 12);
    const legacy = this.segments === 0 ? Buffer.alloc(count * 16) : null;
    this.frames.forEach(({off, size}, i) => {
      const rel = off - this.moviStart;
      ix.writeUInt32LE(rel + 8, 24 + i * 8);
      ix.writeUInt32LE(size, 28 + i * 8);
      if (legacy) {
        legacy.write('00dc', i * 16);
        legacy.writeUInt32LE(size ? 0x10 : 0, i * 16 + 4);
        legacy.writeUInt32LE(rel, i * 16 + 8);
        legacy.writeUInt32LE(size, i * 16 + 12);
      }
    });
    this.write(chunk('ix00', ix));
    this.patch(this.moviSizeAt, u32(this.pos - this.moviStart));
    if (legacy) {
      this.write(chunk('idx1', legacy));
      this.patch(48, u32(count)); // avih 仅描述首段
    }
    this.patch(this.riffStart + 4, u32(this.pos - this.riffStart - 8));
    this.patch(this.superAt + 24 + this.segments * 16,
      Buffer.concat([u64(ixAt), u32(ix.length + 8), u32(count)]));
    this.segments++;
    this.patch(this.superAt + 4, u32(this.segments));
    this.patch(140, u32(this.total)); // strh.dwLength
    this.patch(this.dmlhAt, u32(this.total));
    this.frames = [];
  }

  private append(jpeg: Buffer): void {
    const indexBytes = 40 + (this.frames.length + 1) * (this.segments ? 8 : 24);
    if (this.frames.length && this.pos - this.riffStart + jpeg.length + 9 + indexBytes > SEGMENT_BYTES) {
      if (this.segments + 1 >= MAX_SEGMENTS) throw new Error('AVI 已达分段上限');
      this.finishSegment();
      this.riffStart = this.pos;
      this.write(Buffer.concat([fourcc('RIFF'), u32(0), fourcc('AVIX')]));
      this.beginMovie();
    }
    const off = this.pos;
    this.write(chunk('00dc', jpeg));
    this.frames.push({ off, size: jpeg.length });
    this.total++;
  }

  /** AVI 空视频块表示沿用上一帧，掉帧时无需重复写入整张 JPEG。 */
  holdUntil(end: number): void {
    const empty = Buffer.alloc(0);
    while (this.total && this.total < end) this.append(empty);
  }

  addJpeg(jpeg: Buffer, slot = this.total): boolean {
    if (this.closed || !jpeg.length) return false;
    this.holdUntil(slot);
    this.append(jpeg);
    return true;
  }

  get frameCount(): number {
    return this.total;
  }

  get bytes(): number {
    return this.pos;
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    try {
      this.finishSegment();
    } finally {
      fs.closeSync(this.fd);
    }
  }
}
