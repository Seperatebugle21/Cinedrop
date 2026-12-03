import os from "node:os";
import path from "node:path";

export const CORE_PORT = 47699;
export const ADDON_PORT = 47698;
export const TOKEN = "e2e-token";
export const ROOT = path.join(os.tmpdir(), "cinedrop-e2e");
export const DATA_DIR = path.join(ROOT, "data");
export const MEDIA_DIR = path.join(ROOT, "media");
export const MOVIE = path.join(MEDIA_DIR, "Movies", "Night of the Living Dead (1968).mp4");
export const MKV = path.join(MEDIA_DIR, "Movies", "Test Clip AC3.mkv");
