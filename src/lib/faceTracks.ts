import type { ImageMetadata } from './imageMetadata.ts';

/**
 * Face preview of an existing video (native `jobs_face_refine::compile_tracks`): the refinement's own shots and tracked faces, as one
 * contact sheet. The face list travels in the PNG, so the sheet alone is enough to show and choose the faces again.
 */
export interface H3FaceTracksIntentV1 {
  recipeId: 'h3-face-tracks';
  version: 1;
  samCheckpoint: string;
  sourceVideo: string;
  threshold: number;
  maxObjects: number;
  detectInterval: number;
  sceneThreshold?: number;
  outputPrefix: string;
}
export const facePreviewNode = 'DEAS_H3FacePreview';
/** One tracked face in one shot; frames count from the start of the source video. */
export interface TrackedFace {
  shot: number; first: number; last: number;
  /** Frames it was seen in, and its largest height in pixels. */
  seen: number; height: number;
  /** `[frame, left, top, right, bottom]`, what the refinement recognises it by. */
  boxes: number[][];
}
export interface FacePreview {
  fps: number; frames: number;
  /** Sheet layout: square tiles of this size, `samples` per face, `columns` faces per row. */
  tile: number; samples: number; columns: number;
  /** Faces found; more than listed when the sheet was full. */
  found: number;
  shots: [first: number, end: number][];
  faces: TrackedFace[];
}
/** Shots and faces the refinement leaves as they are (`skip` of `h3-face-refine`). */
export interface FaceSkip { shots?: [number, number][]; tracks?: number[][][] }

const count = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v >= 0;
const numbers = (v: unknown, length: number): v is number[] => Array.isArray(v) && v.length === length && v.every(n => typeof n === 'number' && Number.isFinite(n) && n >= 0);
const record = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v);

/** The face list of a contact sheet, or null when the picture is not one. */
export function facePreviewOf(rows: ImageMetadata): FacePreview | null {
  const text = rows.find(([key]) => key === 'deas_face_tracks')?.[1];
  if (!text) return null;
  let v: unknown;
  try { v = JSON.parse(text); } catch { return null; }
  if (!record(v) || v.version !== 1 || typeof v.fps !== 'number' || !(v.fps > 0) || ![v.frames, v.found].every(count)
    || ![v.tile, v.samples, v.columns].every(n => count(n) && n > 0)
    || !Array.isArray(v.shots) || !v.shots.every(s => numbers(s, 2) && s[0] < s[1]) || !Array.isArray(v.faces)) return null;
  const shots = v.shots.length;
  const face = (f: unknown): f is TrackedFace => record(f) && [f.shot, f.first, f.last, f.seen, f.height].every(count) && (f.shot as number) < shots
    && Array.isArray(f.boxes) && f.boxes.length > 0 && f.boxes.every(b => numbers(b, 5));
  if (!v.faces.every(face)) return null;
  const { fps, frames, tile, samples, columns, found, faces } = v as unknown as FacePreview;
  return { fps, frames, tile, samples, columns, found, shots: v.shots as [number, number][], faces };
}
/** Faces (by index) left out → what the run sends. A shot without a face left in it is skipped as a whole. */
export function faceSkip(preview: FacePreview, off: ReadonlySet<number>): FaceSkip | undefined {
  const inShot = (shot: number) => preview.faces.flatMap((f, i) => f.shot === shot ? [i] : []);
  const empty = new Set(preview.shots.flatMap((_, shot) => { const all = inShot(shot); return all.length && all.every(i => off.has(i)) ? [shot] : []; }));
  const shots = [...empty].map(shot => preview.shots[shot]);
  const tracks = preview.faces.flatMap((f, i) => off.has(i) && !empty.has(f.shot) ? [f.boxes] : []);
  return shots.length || tracks.length ? { ...(shots.length ? { shots } : {}), ...(tracks.length ? { tracks } : {}) } : undefined;
}
