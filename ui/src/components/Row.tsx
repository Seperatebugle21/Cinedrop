import { ChevronLeft, ChevronRight } from "lucide-react";
import { useRef } from "react";
import { Link } from "react-router-dom";

export function Row({ title, more, children }: { title: string; more?: string; children: React.ReactNode }) {
  const track = useRef<HTMLDivElement>(null);
  const scroll = (dir: number) => {
    const el = track.current;
    if (el) el.scrollBy({ left: dir * el.clientWidth * 0.85, behavior: "smooth" });
  };
  return (
    <section className="row">
      <div className="row-head">
        <h2 className="row-title">{title}</h2>
        {more && (
          <Link className="row-more" to={more}>
            See all
          </Link>
        )}
      </div>
      <div className="row-track-wrap">
        <button className="row-arrow" aria-label="Scroll left" onClick={() => scroll(-1)} tabIndex={-1}>
          <ChevronLeft />
        </button>
        <div className="row-track" ref={track}>
          {children}
        </div>
        <button className="row-arrow right" aria-label="Scroll right" onClick={() => scroll(1)} tabIndex={-1}>
          <ChevronRight />
        </button>
      </div>
    </section>
  );
}
