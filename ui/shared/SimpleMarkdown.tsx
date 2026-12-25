import type { ComponentChildren } from 'preact';

export interface SimpleMarkdownProps {
  markdown: string;
  onOpenUrl?: (url: string) => void;
}

const SAFE_URL_RE = /^https:\/\/[^\s<>()]+$/i;

function renderInline(text: string, onOpenUrl?: (url: string) => void): ComponentChildren[] {
  const nodes: ComponentChildren[] = [];
  // 依次匹配：行内代码 `...`、链接 [label](url)、粗体 **...**、斜体 *...*
  const tokenRe = /`([^`\n]+)`|\[([^\]\n]+)\]\((https?:\/\/[^\s)]+)\)|\*\*([^*\n]+)\*\*|\*([^*\n]+)\*/g;
  let last = 0;
  let key = 0;
  let m: RegExpExecArray | null;
  while ((m = tokenRe.exec(text)) !== null) {
    if (m.index > last) nodes.push(text.slice(last, m.index));
    if (m[1] !== undefined) {
      nodes.push(<code key={key++}>{m[1]}</code>);
    } else if (m[2] !== undefined && m[3] !== undefined) {
      const label = m[2];
      const url = m[3];
      if (SAFE_URL_RE.test(url) && onOpenUrl) {
        nodes.push(
          <a
            key={key++}
            href={url}
            onClick={(e) => {
              e.preventDefault();
              onOpenUrl(url);
            }}
          >
            {label}
          </a>,
        );
      } else {
        nodes.push(label);
      }
    } else if (m[4] !== undefined) {
      nodes.push(<strong key={key++}>{renderInline(m[4], onOpenUrl)}</strong>);
    } else if (m[5] !== undefined) {
      nodes.push(<em key={key++}>{m[5]}</em>);
    }
    last = tokenRe.lastIndex;
  }
  if (last < text.length) nodes.push(text.slice(last));
  return nodes;
}

interface ListItemNode {
  text: string;
  children: string[];
}

/**
 * 纯受控轻量 Markdown 渲染器（零外部依赖、零 dangerouslySetInnerHTML），
 * 专用于展示更新日志中的标题、分段、列表、引用、行内代码、粗体与安全 HTTPS 链接。
 */
export function SimpleMarkdown({ markdown, onOpenUrl }: SimpleMarkdownProps) {
  const lines = String(markdown || '').replace(/\r\n/g, '\n').split('\n');
  const blocks: ComponentChildren[] = [];
  let i = 0;
  let key = 0;

  while (i < lines.length) {
    const raw = lines[i];
    const trimmed = raw.trim();
    if (!trimmed) {
      i++;
      continue;
    }

    // 围栏代码块 ```
    if (trimmed.startsWith('```')) {
      const codeLines: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith('```')) {
        codeLines.push(lines[i]);
        i++;
      }
      if (i < lines.length) i++;
      blocks.push(
        <pre key={key++} class="ak-md-pre">
          <code>{codeLines.join('\n')}</code>
        </pre>,
      );
      continue;
    }

    // 分隔线 --- / ***
    if (/^(-{3,}|\*{3,}|_{3,})$/.test(trimmed)) {
      blocks.push(<hr key={key++} class="ak-md-hr" />);
      i++;
      continue;
    }

    // 标题 #..####
    const heading = trimmed.match(/^(#{1,4})\s+(.+)$/);
    if (heading) {
      const level = heading[1].length;
      const content = renderInline(heading[2].trim(), onOpenUrl);
      if (level <= 2) blocks.push(<h3 key={key++} class="ak-md-h3">{content}</h3>);
      else blocks.push(<h4 key={key++} class="ak-md-h4">{content}</h4>);
      i++;
      continue;
    }

    // 引用块 >
    if (trimmed.startsWith('>')) {
      const quoteLines: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith('>')) {
        quoteLines.push(lines[i].trim().replace(/^>\s?/, ''));
        i++;
      }
      blocks.push(
        <blockquote key={key++} class="ak-md-quote">
          {quoteLines.map((ql, idx) => (
            <p key={idx}>{renderInline(ql, onOpenUrl)}</p>
          ))}
        </blockquote>,
      );
      continue;
    }

    // 无序列表 - / *（支持 2+ 空格缩进的二级子列表）
    if (/^\s*[-*]\s+/.test(raw)) {
      const items: ListItemNode[] = [];
      while (i < lines.length) {
        const cur = lines[i];
        const top = cur.match(/^[-*]\s+(.+)$/);
        if (top) {
          items.push({ text: top[1].trim(), children: [] });
          i++;
          continue;
        }
        const sub = cur.match(/^\s{2,}[-*]\s+(.+)$/);
        if (sub && items.length > 0) {
          items[items.length - 1].children.push(sub[1].trim());
          i++;
          continue;
        }
        break;
      }
      blocks.push(
        <ul key={key++} class="ak-md-ul">
          {items.map((item, idx) => (
            <li key={idx}>
              <span>{renderInline(item.text, onOpenUrl)}</span>
              {item.children.length > 0 && (
                <ul class="ak-md-sub">
                  {item.children.map((ch, sIdx) => (
                    <li key={sIdx}>{renderInline(ch, onOpenUrl)}</li>
                  ))}
                </ul>
              )}
            </li>
          ))}
        </ul>,
      );
      continue;
    }

    // 有序列表 1.
    if (/^\s*\d+\.\s+/.test(raw)) {
      const items: string[] = [];
      while (i < lines.length) {
        const ord = lines[i].match(/^\s*\d+\.\s+(.+)$/);
        if (!ord) break;
        items.push(ord[1].trim());
        i++;
      }
      blocks.push(
        <ol key={key++} class="ak-md-ol">
          {items.map((item, idx) => (
            <li key={idx}>{renderInline(item, onOpenUrl)}</li>
          ))}
        </ol>,
      );
      continue;
    }

    // 普通段落（合并相邻非空普通行）
    const para: string[] = [];
    while (i < lines.length) {
      const cur = lines[i];
      const t = cur.trim();
      if (!t || t.startsWith('```') || t.startsWith('>') || /^(#{1,4})\s+/.test(t) || /^\s*[-*]\s+/.test(cur) || /^\s*\d+\.\s+/.test(cur) || /^(-{3,}|\*{3,}|_{3,})$/.test(t)) {
        break;
      }
      para.push(t);
      i++;
    }
    if (para.length) {
      blocks.push(
        <p key={key++} class="ak-md-p">
          {renderInline(para.join(' '), onOpenUrl)}
        </p>,
      );
    } else {
      i++;
    }
  }

  return <div class="ak-md">{blocks}</div>;
}
