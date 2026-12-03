// Runs once in the main Playwright process: fresh data dir and generated media.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { DATA_DIR, MEDIA_DIR, MKV, MOVIE, ROOT } from "./env";

export function prepare() {
  fs.rmSync(DATA_DIR, { recursive: true, force: true });
  fs.mkdirSync(DATA_DIR, { recursive: true });
  fs.mkdirSync(path.dirname(MOVIE), { recursive: true });
  const ff = (args: string[]) => execFileSync("ffmpeg", ["-v", "error", "-y", ...args], { stdio: "inherit" });
  if (!fs.existsSync(MOVIE)) {
    const chapters = path.join(ROOT, "chapters.txt");
    fs.writeFileSync(
      chapters,
      ";FFMETADATA1\n" +
        [
          [0, 20000, "Intro"],
          [20000, 100000, "Story"],
          [100000, 120000, "Credits"],
        ]
          .map(([s, e, t]) => `[CHAPTER]\nTIMEBASE=1/1000\nSTART=${s}\nEND=${e}\ntitle=${t}\n`)
          .join(""),
    );
    ff(["-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=24", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000", "-i", chapters, "-map_metadata", "2", "-map", "0:v", "-map", "1:a", "-t", "120", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", MOVIE]);
  }
  fs.writeFileSync(MOVIE.replace(/\.mp4$/, ".en.srt"), "1\n00:00:01,000 --> 00:00:04,000\nHello from the subtitle test\n\n2\n00:00:05,000 --> 00:00:09,000\nSecond line\n");
  if (!fs.existsSync(MKV)) {
    ff(["-f", "lavfi", "-i", "testsrc2=size=640x360:rate=24", "-f", "lavfi", "-i", "sine=frequency=330", "-t", "30", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "ac3", MKV]);
  }
  void MEDIA_DIR;
}
