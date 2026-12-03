// What the WebView can decode natively; the core uses this to decide between
// direct play, remux and transcode.
export interface ClientCaps {
  hevc: boolean;
  av1: boolean;
  vp9: boolean;
  ac3: boolean;
  eac3: boolean;
  flac: boolean;
}

let cached: ClientCaps | null = null;

export function clientCaps(): ClientCaps {
  if (cached) return cached;
  const ms = (t: string) => {
    try {
      return typeof MediaSource !== "undefined" && MediaSource.isTypeSupported(t);
    } catch {
      return false;
    }
  };
  cached = {
    hevc: ms('video/mp4; codecs="hvc1.1.6.L120.90"') || ms('video/mp4; codecs="hev1.1.6.L120.90"'),
    av1: ms('video/mp4; codecs="av01.0.08M.08"'),
    vp9: ms('video/webm; codecs="vp9"'),
    ac3: ms('audio/mp4; codecs="ac-3"'),
    eac3: ms('audio/mp4; codecs="ec-3"'),
    flac: ms('audio/mp4; codecs="flac"'),
  };
  return cached;
}
