import { DEFAULT_EXPAND_SHORTCUT } from '@engine/collapse-shortcut';
import { ShortcutRecorder } from './ShortcutRecorder';

export function ExpandShortcut({ value, conflictWith, change }: {
  value?: string;
  conflictWith?: string;
  change: (value: string) => void;
}) {
  return (
    <ShortcutRecorder
      role="expand"
      label="展开敌情 / Ban 位快捷键录键框"
      defaultValue={DEFAULT_EXPAND_SHORTCUT}
      value={value}
      conflictWith={conflictWith}
      change={change}
    />
  );
}
