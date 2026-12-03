import { useState } from "react";

/// Image that fades in and falls back gracefully when artwork is missing.
export function Img({ src, alt, className, fallback }: { src?: string; alt: string; className?: string; fallback?: React.ReactNode }) {
  const [state, setState] = useState<"loading" | "loaded" | "error">("loading");
  if (!src || state === "error") return <>{fallback ?? null}</>;
  return (
    <img
      src={src}
      alt={alt}
      loading="lazy"
      decoding="async"
      draggable={false}
      className={`${className ?? ""} ${state === "loaded" ? "loaded" : ""}`}
      onLoad={() => setState("loaded")}
      onError={() => setState("error")}
    />
  );
}
