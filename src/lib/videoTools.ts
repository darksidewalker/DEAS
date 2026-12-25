import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';
import { listMedia, type MediaItem } from './media.ts';

/** Compare videos (PLAN R-01) and Assemble videos (PLAN R-02): opened from any media list, shown once by the shell. */
export const OPEN_VIDEO_TOOL = 'deas:open-video-tool';
export type VideoTool = 'compare' | 'assemble';
export interface VideoToolRequest { tool: VideoTool; items: MediaItem[] }
export const ASSEMBLY_MIN = 2, ASSEMBLY_MAX = 16;

/** The local videos of a selection, in its order and without repeats. */
export function localVideos(items: MediaItem[]): MediaItem[] {
  const seen = new Set<string>();
  return items.filter(i => i.media === 'video' && !!i.path && !seen.has(i.path) && !!seen.add(i.path))
    .map(i => ({ name: i.name, src: i.src, media: i.media, path: i.path }));
}
export function openVideoTool(tool: VideoTool, items: MediaItem[]) {
  window.dispatchEvent(new CustomEvent<VideoToolRequest>(OPEN_VIDEO_TOOL, { detail: { tool, items: localVideos(items) } }));
}

export const fileName = (path: string) => path.split(/[\\/]/).at(-1) ?? path;
const folderOf = (path: string) => path.replace(/[\\/][^\\/]*$/, '');
export const videoItem = (path: string): MediaItem => ({ name: fileName(path), path, media: 'video', src: isTauri() ? convertFileSrc(path) : path });
/** Videos chosen in the native open dialog; empty when cancelled. */
export async function pickVideos(title: string): Promise<MediaItem[]> {
  const paths = await invoke<string[]>('native_videos_pick', { title });
  if (!Array.isArray(paths) || paths.some(p => typeof p !== 'string')) throw new Error('Invalid native video selection');
  return paths.map(videoItem);
}
/** The other videos beside `path`, newest first (at most 200). */
export async function siblingVideos(path: string): Promise<MediaItem[]> {
  const { entries } = await listMedia(folderOf(path), 1);
  return entries.filter(e => e.kind === 'file' && e.media === 'video' && e.path !== path)
    .sort((a, b) => b.modified - a.modified).slice(0, 200).map(e => videoItem(e.path));
}

export const assemblyLayouts = ['row', 'column', 'grid'] as const;
export type AssemblyLayout = typeof assemblyLayouts[number];
export const assemblyFits = ['contain', 'cover', 'stretch'] as const;
export type AssemblyFit = typeof assemblyFits[number];
export const assemblyShapes = ['auto', '16:9', '4:3', '1:1', '3:4', '9:16'] as const;
export type AssemblyShape = typeof assemblyShapes[number];
export const assemblyEdges = [1280, 1920, 2560, 3840, 7680] as const;
export const labelPositions = ['top-left', 'top', 'top-right', 'bottom-left', 'bottom', 'bottom-right'] as const;
export type LabelPosition = typeof labelPositions[number];
export const assemblyQualities = ['high', 'balanced', 'small'] as const;
export type AssemblyQuality = typeof assemblyQualities[number];
export type AssemblySound = { kind: 'none' } | { kind: 'mix' } | { kind: 'clip'; index: number };
export interface AssemblyRequest {
  clips: { path: string; label: string }[];
  layout: AssemblyLayout; columns: number; fit: AssemblyFit; shape: AssemblyShape; maxEdge: number;
  length: 'longest' | 'shortest'; labels?: { position: LabelPosition; size: number };
  sound: AssemblySound; quality: AssemblyQuality; encoder: 'auto' | 'cpu';
}
export interface AssemblyVerdict { width: number; height: number; columns: number; rows: number; fps: number; seconds: number; sounds: number }
export interface AssemblyStatus { id: string; state: 'running' | 'succeeded' | 'failed' | 'cancelled'; progress: number; seconds: number; path: string | null; error: string | null; encoder?: string }

export const planAssembly = (request: AssemblyRequest) => invoke<AssemblyVerdict>('native_video_assembly_plan', { request });
export const previewAssembly = (request: AssemblyRequest, at: number) => invoke<string>('native_video_assembly_preview', { request, at });
/** Native Save dialog, then the background job; null when the dialog was cancelled. */
export const startAssembly = (request: AssemblyRequest, title: string) => invoke<AssemblyStatus | null>('native_video_assembly_start', { request, title });
export const assemblyStatus = () => invoke<AssemblyStatus | null>('native_video_assembly_status');
export const cancelAssembly = (id: string) => invoke<boolean>('native_video_assembly_cancel', { id });

const SHARED = ['TOOL', 'CLIP', 'WRITE', 'FFMPEG'], OWN = ['BUSY', 'PLAN', 'SILENT', 'FONT', 'ENCODER'];
/** The message for a native code of either tool; anything else is shown as it is. */
export function videoToolError(error: unknown, t: (key: string) => string): string {
  const code = String(error).replace(/^Error: /, ''), end = /^(?:TVE_FINISH|VIDEO_ASSEMBLY)_([A-Z]+)$/.exec(code)?.[1] ?? '';
  return SHARED.includes(end) ? t(`studio.tve.finish.error.TVE_FINISH_${end}`) : OWN.includes(end) ? t(`videoTools.error.${end}`) : code;
}
/** `1:05.2`, for clip facts. */
export function shortTime(seconds: number): string {
  const tenths = Math.round(seconds * 10), minutes = Math.floor(tenths / 600);
  return `${minutes}:${String(Math.floor(tenths % 600 / 10)).padStart(2, '0')}.${tenths % 10}`;
}
export const shortRate = (fps: number) => String(Math.round(fps * 100) / 100);
