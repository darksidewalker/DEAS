import { useEffect, useState } from 'react';
import { OPEN_VIDEO_TOOL, type VideoToolRequest } from '../../lib/videoTools';
import { VideoAssembly } from './VideoAssembly';
import { VideoCompare } from './VideoCompare';
import './videoTools.css';

/** Shows Compare videos or Assemble videos when a media list asks for it. Mounted once, beside the views. */
export function VideoTools() {
  const [open, setOpen] = useState<(VideoToolRequest & { n: number }) | null>(null);
  useEffect(() => {
    const show = (event: Event) => {
      const detail = (event as CustomEvent<VideoToolRequest>).detail;
      if (detail) setOpen(old => ({ ...detail, n: (old?.n ?? 0) + 1 }));
    };
    window.addEventListener(OPEN_VIDEO_TOOL, show);
    return () => window.removeEventListener(OPEN_VIDEO_TOOL, show);
  }, []);
  if (!open) return null;
  const Tool = open.tool === 'compare' ? VideoCompare : VideoAssembly;
  return <Tool key={open.n} items={open.items} onClose={() => setOpen(null)}/>;
}
