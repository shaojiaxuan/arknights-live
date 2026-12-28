import { useEffect, useRef, useState } from 'preact/hooks';
import {
  captureShortcutFromKeyboardEvent,
  formatShortcutCompact,
  getShortcutConflictReason,
} from '@engine/collapse-shortcut';

export interface ShortcutRecorderProps {
  role: 'collapse' | 'expand';
  label: string;
  defaultValue: string;
  value?: string;
  conflictWith?: string;
  change: (value: string) => void;
}

let activeRecorderCount = 0;

function acquireHotkeySuspend(): void {
  activeRecorderCount += 1;
  void window.api?.overlayHotkeysSuspend?.(true);
}

function releaseHotkeySuspend(): void {
  if (activeRecorderCount > 0) activeRecorderCount -= 1;
  if (activeRecorderCount === 0) {
    void window.api?.overlayHotkeysSuspend?.(false);
  }
}

function formatRecorderValue(value: string): string {
  if (!value) return '已禁用（点击录键）';
  const pretty = formatShortcutCompact(value);
  if (value === '`') return '`（反引号）';
  if (pretty !== value && value.length <= 10) return pretty;
  return value
    .replace(/\bNumAdd\b/, 'Num+')
    .replace(/\bNumSub\b/, 'Num-')
    .replace(/\bNumMult\b/, 'Num*')
    .replace(/\bNumDiv\b/, 'Num/')
    .replace(/\bNumDec\b/, 'Num.');
}

export function ShortcutRecorder({
  role,
  label,
  defaultValue,
  value,
  conflictWith,
  change,
}: ShortcutRecorderProps) {
  const [recording, setRecording] = useState(false);
  const [errorMsg, setErrorMsg] = useState('');
  const recordingRef = useRef(false);
  const buttonRef = useRef<HTMLButtonElement | null>(null);
  const handledEventsRef = useRef<WeakSet<object>>(new WeakSet());
  recordingRef.current = recording;

  useEffect(() => {
    setErrorMsg('');
  }, [value, conflictWith]);

  const current = value ?? defaultValue;

  const handleKeyEvent = (e: KeyboardEvent) => {
    if (!recordingRef.current) return;
    if (e && typeof e === 'object') {
      if (handledEventsRef.current.has(e)) return;
      handledEventsRef.current.add(e);
    }
    e.preventDefault?.();
    e.stopPropagation?.();
    const res = captureShortcutFromKeyboardEvent(e, role, conflictWith);
    if (res.status === 'ignore') return;
    if (res.status === 'cancel') {
      setRecording(false);
      setErrorMsg('');
      return;
    }
    if (res.status === 'error') {
      setErrorMsg(res.reason);
      return;
    }
    setRecording(false);
    setErrorMsg('');
    if (res.shortcut !== value) change(res.shortcut);
  };

  const handleKeyRef = useRef(handleKeyEvent);
  handleKeyRef.current = handleKeyEvent;

  useEffect(() => {
    if (!recording) return;
    acquireHotkeySuspend();
    const onWinKey = (e: KeyboardEvent) => handleKeyRef.current(e);
    const onWinBlur = () => setRecording(false);
    const onPointerDown = (e: Event) => {
      const target = e.target as Node | null;
      if (buttonRef.current && target && !buttonRef.current.contains(target)) {
        setRecording(false);
      }
    };
    const onVisibility = () => {
      if (typeof document !== 'undefined' && document.hidden) setRecording(false);
    };
    window.addEventListener('keydown', onWinKey, true);
    window.addEventListener('blur', onWinBlur);
    window.addEventListener('pointerdown', onPointerDown, true);
    if (typeof document !== 'undefined') document.addEventListener('visibilitychange', onVisibility);
    return () => {
      window.removeEventListener('keydown', onWinKey, true);
      window.removeEventListener('blur', onWinBlur);
      window.removeEventListener('pointerdown', onPointerDown, true);
      if (typeof document !== 'undefined') document.removeEventListener('visibilitychange', onVisibility);
      releaseHotkeySuspend();
    };
  }, [recording]);

  const activeConflict = getShortcutConflictReason(current, role, conflictWith);
  const shownError = errorMsg || activeConflict || '';

  return (
    <div class="shortcut-editor">
      <div class="shortcut-controls">
        <button
          ref={buttonRef}
          type="button"
          class={'shortcut-recorder' + (recording ? ' is-recording' : '') + (!current ? ' is-empty' : '')}
          aria-label={label}
          aria-pressed={recording}
          data-shortcut-role={role}
          data-recording={recording ? '1' : undefined}
          disabled={value == null}
          title={recording ? '直接按下任意安全键或组合键录入，按 Esc 取消' : '点击后按下键盘快捷键即可自定义'}
          onClick={() => {
            if (value == null) return;
            setErrorMsg('');
            setRecording((prev) => !prev);
          }}
          onBlur={() => {
            if (recordingRef.current) setRecording(false);
          }}
          onKeyDown={handleKeyEvent}
        >
          {recording ? '请按下快捷键…（Esc 取消）' : formatRecorderValue(current)}
        </button>
        <button
          type="button"
          class="btn-ghost"
          data-shortcut-clear={role}
          disabled={value == null || !current}
          onClick={() => {
            setRecording(false);
            setErrorMsg('');
            if (value !== '') change('');
          }}
        >
          禁用
        </button>
        <button
          type="button"
          class="btn-ghost"
          data-shortcut-reset={role}
          disabled={value == null || current === defaultValue}
          onClick={() => {
            setRecording(false);
            const reason = getShortcutConflictReason(defaultValue, role, conflictWith);
            if (reason) {
              setErrorMsg(reason);
              return;
            }
            setErrorMsg('');
            change(defaultValue);
          }}
        >
          默认
        </button>
      </div>
      {shownError && <span role="alert" class="shortcut-error">{shownError}</span>}
    </div>
  );
}
