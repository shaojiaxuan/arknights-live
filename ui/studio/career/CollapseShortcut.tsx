import { DEFAULT_COLLAPSE_SHORTCUT } from '@engine/collapse-shortcut';
import { ShortcutRecorder } from './ShortcutRecorder';

export function CollapseShortcut({ value, conflictWith, change }: {
  value?: string;
  conflictWith?: string;
  change: (value: string) => void;
}) {
  return (
    <ShortcutRecorder
      role="collapse"
      label="收起 / 恢复全局快捷键录键框"
      defaultValue={DEFAULT_COLLAPSE_SHORTCUT}
      value={value}
      conflictWith={conflictWith}
      change={change}
    />
  );
}
