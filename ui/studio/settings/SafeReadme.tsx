/**
 * 插件 README.md 纯安全渲染器：
 * - 仅构造受控 Preact VNode，零 dangerouslySetInnerHTML、零原始 HTML 注入、零脚本与外链执行。
 * - 支持标题、段落、无序/有序列表、引用、分割线、围栏代码块（含 info string / 4+ 反引号）、行内代码与加粗。
 */
import type { ComponentChildren } from 'preact';

type Block =
  | { kind: 'heading'; level: 1 | 2 | 3 | 4; text: string }
  | { kind: 'code'; lang: string; text: string }
  | { kind: 'ul'; items: string[] }
  | { kind: 'ol'; items: string[] }
  | { kind: 'quote'; lines: string[] }
  | { kind: 'hr' }
  | { kind: 'p'; text: string };

const FENCE_OPEN_RE = /^(`{3,})([^`]*)$/;
const HEADING_RE = /^(#{1,4})\s+(.+)$/;
const HR_RE = /^(?:-{3,}|\*{3,}|_{3,})$/;
const UL_RE = /^[-*+]\s+/;
const OL_RE = /^\d+\.\s+/;

function isBlockBoundary(trimmed: string): boolean {
  return (
    !trimmed ||
    FENCE_OPEN_RE.test(trimmed) ||
    HEADING_RE.test(trimmed) ||
    HR_RE.test(trimmed) ||
    trimmed.startsWith('>') ||
    UL_RE.test(trimmed) ||
    OL_RE.test(trimmed)
  );
}

function renderInline(text: string): ComponentChildren[] {
  const out: ComponentChildren[] = [];
  const tokenRe = /(`[^`]+`|\*\*[^*]+\*\*|\[([^\]]+)\]\(([^)]+)\))/g;
  let last = 0;
  let m: RegExpExecArray | null;
  let keyIdx = 0;
  while ((m = tokenRe.exec(text)) !== null) {
    if (m.index > last) out.push(text.slice(last, m.index));
    const tok = m[0];
    if (tok.startsWith('`') && tok.endsWith('`')) {
      out.push(<code key={`c${keyIdx++}`}>{tok.slice(1, -1)}</code>);
    } else if (tok.startsWith('**') && tok.endsWith('**')) {
      out.push(<strong key={`b${keyIdx++}`}>{tok.slice(2, -2)}</strong>);
    } else if (m[2] !== undefined && m[3] !== undefined) {
      const label = m[2];
      const url = m[3].trim();
      if (/^https?:\/\//i.test(url)) {
        out.push(
          <span key={`l${keyIdx++}`} class="plg-md-link" title={url}>
            {label}
          </span>,
        );
      } else {
        out.push(label);
      }
    }
    last = m.index + tok.length;
  }
  if (last < text.length) out.push(text.slice(last));
  return out;
}

function parseBlocks(markdown: string): Block[] {
  const lines = markdown.replace(/\r\n?/g, '\n').split('\n');
  const blocks: Block[] = [];
  let i = 0;

  while (i < lines.length) {
    const trimmed = lines[i].trim();
    if (!trimmed) {
      i++;
      continue;
    }

    const fence = FENCE_OPEN_RE.exec(trimmed);
    if (fence) {
      const tickCount = fence[1].length;
      const lang = (fence[2] || '').trim().split(/\s+/)[0] || '';
      const closeRe = new RegExp('^`{' + tickCount + ',}\\s*$');
      const codeLines: string[] = [];
      i++;
      while (i < lines.length && !closeRe.test(lines[i].trim())) {
        codeLines.push(lines[i]);
        i++;
      }
      if (i < lines.length) i++;
      blocks.push({ kind: 'code', lang, text: codeLines.join('\n') });
      continue;
    }

    const heading = HEADING_RE.exec(trimmed);
    if (heading) {
      const level = Math.min(4, heading[1].length) as 1 | 2 | 3 | 4;
      blocks.push({ kind: 'heading', level, text: heading[2].replace(/\s+#+\s*$/, '').trim() });
      i++;
      continue;
    }

    if (HR_RE.test(trimmed)) {
      blocks.push({ kind: 'hr' });
      i++;
      continue;
    }

    if (trimmed.startsWith('>')) {
      const qLines: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith('>')) {
        qLines.push(lines[i].trim().replace(/^>\s?/, ''));
        i++;
      }
      blocks.push({ kind: 'quote', lines: qLines });
      continue;
    }

    if (UL_RE.test(trimmed)) {
      const items: string[] = [];
      while (i < lines.length && UL_RE.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(UL_RE, ''));
        i++;
      }
      blocks.push({ kind: 'ul', items });
      continue;
    }

    if (OL_RE.test(trimmed)) {
      const items: string[] = [];
      while (i < lines.length && OL_RE.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(OL_RE, ''));
        i++;
      }
      blocks.push({ kind: 'ol', items });
      continue;
    }

    const paraLines: string[] = [];
    while (i < lines.length && !isBlockBoundary(lines[i].trim())) {
      paraLines.push(lines[i].trim());
      i++;
    }
    if (paraLines.length === 0) {
      // 无条件推进守卫：任何未命中块规则的行都降级为段落，杜绝死循环
      paraLines.push(trimmed);
      i++;
    }
    blocks.push({ kind: 'p', text: paraLines.join(' ') });
  }

  return blocks;
}

export function SafeReadme({ markdown }: { markdown: string }) {
  const blocks = parseBlocks(markdown);
  if (!blocks.length) return null;
  return (
    <div class="plg-readme">
      {blocks.map((block, idx) => {
        if (block.kind === 'heading') {
          if (block.level === 1) return <h3 key={idx}>{renderInline(block.text)}</h3>;
          if (block.level === 2) return <h4 key={idx}>{renderInline(block.text)}</h4>;
          return <h5 key={idx}>{renderInline(block.text)}</h5>;
        }
        if (block.kind === 'code') {
          return (
            <pre key={idx} class="plg-md-pre">
              <code>{block.text}</code>
            </pre>
          );
        }
        if (block.kind === 'ul') {
          return (
            <ul key={idx}>
              {block.items.map((item, j) => (
                <li key={j}>{renderInline(item)}</li>
              ))}
            </ul>
          );
        }
        if (block.kind === 'ol') {
          return (
            <ol key={idx}>
              {block.items.map((item, j) => (
                <li key={j}>{renderInline(item)}</li>
              ))}
            </ol>
          );
        }
        if (block.kind === 'quote') {
          return (
            <blockquote key={idx} class="plg-md-quote">
              {block.lines.map((line, j) => (
                <p key={j}>{renderInline(line)}</p>
              ))}
            </blockquote>
          );
        }
        if (block.kind === 'hr') {
          return <hr key={idx} class="plg-md-hr" />;
        }
        return <p key={idx}>{renderInline(block.text)}</p>;
      })}
    </div>
  );
}
