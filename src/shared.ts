import { h } from './ui';
import factoryLogo from './assets/factory.png';
import claudeLogo from './assets/claude.svg';
import codexLogo from './assets/codex.svg';
import antigravityLogo from './assets/antigravity.svg';

export type Engine = 'droid' | 'claude' | 'codex' | 'antigravity';
export interface Settings {
  engine: Engine; models: Record<string, string>; autonomy: string; voice: string;
  smart_clean: boolean; duck: boolean; sounds: boolean; summon_key: string; dictate_key: string; dictate_mode: string;
  default_cwd: string; autostart: boolean;
}
export interface Status { engines: Record<string, boolean>; voices: Record<string, boolean>; stt: string; platform: string; hyprland: boolean; config: string; version: string }

export const NAMES: Record<Engine, string> = { droid: 'Factory', claude: 'Claude Code', codex: 'Codex', antigravity: 'Gemini' };
export const ORDER: Engine[] = ['droid', 'claude', 'codex', 'antigravity'];
const LOGOS: Record<Engine, string> = { droid: factoryLogo, claude: claudeLogo, codex: codexLogo, antigravity: antigravityLogo };
export const logo = (e: Engine, size = 14) =>
  h('img', { class: 'logo', src: LOGOS[e] ?? LOGOS.droid, width: size, height: size, alt: NAMES[e] ?? e, title: NAMES[e] ?? e, draggable: 'false' });
export type Voice = 'droid' | 'claude' | 'codex';
export const VOICES: Voice[] = ['droid', 'claude', 'codex'];
export const VOICE_NAMES: Record<Voice, string> = { droid: 'Factory', claude: 'Claude', codex: 'ChatGPT' };
export const voiceReady = (s: Status) => !!s.voices[s.stt];
export const emptyStatus = (): Status => ({ engines: {}, voices: {}, stt: 'none', platform: '', hyprland: false, config: '', version: '' });
