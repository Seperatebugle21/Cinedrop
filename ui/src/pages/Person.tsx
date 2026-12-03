import { useParams } from "react-router-dom";
import { img } from "../api/client";
import { usePerson } from "../api/hooks";
import { Card } from "../components/Card";
import { ErrorState, GridSkeleton } from "../components/States";

export function PersonPage() {
  const { id = "" } = useParams();
  const p = usePerson(id);
  if (p.error) return <ErrorState error={p.error} onRetry={() => p.refetch()} />;
  if (!p.data)
    return (
      <div className="page">
        <GridSkeleton />
      </div>
    );
  const d = p.data;
  return (
    <div className="page">
      <div className="flex" style={{ gap: 28, alignItems: "flex-start", marginBottom: 34 }}>
        <div className="person-photo" style={{ width: 160, height: 160, margin: 0, flex: "none", backgroundImage: d.photo ? `url("${img(d.photo)}")` : undefined }}>
          {!d.photo && d.name.slice(0, 1)}
        </div>
        <div style={{ maxWidth: 760 }}>
          <h1 className="page-title">{d.name}</h1>
          {d.knownFor && <p className="page-sub">{d.knownFor}</p>}
          {d.biography && (
            <p className="muted selectable" style={{ marginTop: 12, lineHeight: 1.65, display: "-webkit-box", WebkitLineClamp: 6, WebkitBoxOrient: "vertical", overflow: "hidden" }}>
              {d.biography}
            </p>
          )}
        </div>
      </div>
      <h2 className="section-title">Known for</h2>
      <div className="grid">
        {d.credits.map((m) => (
          <Card key={m.id} item={m} />
        ))}
      </div>
      {d.credits.length === 0 && <p className="muted">No titles found for this person.</p>}
    </div>
  );
}
