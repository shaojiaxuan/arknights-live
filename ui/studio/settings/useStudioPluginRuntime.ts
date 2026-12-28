/**
 * Studio 主窗口插件运行时：
 * - 同步主题包热切换（mountPluginThemeSync）；
 * - 单点托管 PluginAudioBus 播放语音/音效事件（避免 Studio/Overlay/SideRail 三窗叠音）；
 * - 提供设置页「试听」入口复用同一个音频总线实例。
 */
import { useEffect } from 'preact/hooks';
import { PluginAudioBus, type PreviewClipCallbacks } from '@shared/audio-bus';
import { mountPluginThemeSync } from '@shared/theme-runtime';
import type { StudioBridgeApi } from '../types';

const sharedAudioBus = new PluginAudioBus();

export function previewPluginVoiceClip(clipUrl: string, volumeScale = 1, callbacks?: PreviewClipCallbacks): boolean {
  return sharedAudioBus.previewClip(clipUrl, volumeScale, callbacks);
}

export function stopPluginVoicePreview(): void {
  sharedAudioBus.stopAll();
}

export function useStudioPluginRuntime(api: StudioBridgeApi | undefined): void {
  useEffect(() => {
    if (!api) return;
    let alive = true;
    let gotStatePush = false;

    const cleanupTheme = mountPluginThemeSync(api);

    const applyVoiceState = (
      activeVoice: Parameters<PluginAudioBus['configure']>[0],
      audio: Parameters<PluginAudioBus['configure']>[1],
    ) => {
      if (!alive) return;
      sharedAudioBus.configure(activeVoice, audio);
    };

    const unsubState =
      api.onPluginsState?.((snap) => {
        gotStatePush = true;
        applyVoiceState(snap.activeVoice, snap.audio);
      }) ?? (() => {});

    const unsubEvent =
      api.onPluginEvent?.((event) => {
        if (!alive) return;
        sharedAudioBus.dispatch(event);
      }) ?? (() => {});

    void api
      .pluginsState?.()
      .then((snap) => {
        if (alive && !gotStatePush && snap) {
          applyVoiceState(snap.activeVoice, snap.audio);
        }
      })
      .catch(() => {});

    return () => {
      alive = false;
      cleanupTheme();
      unsubState();
      unsubEvent();
      sharedAudioBus.stopAll();
    };
  }, [api]);
}
