import { AlertTriangle, RotateCw, type LucideIcon } from "lucide-react";
import { errorMessage } from "../api/client";

export function Spinner({ large }: { large?: boolean }) {
  return <div className={`spinner ${large ? "lg" : ""}`} role="status" aria-label="Loading" />;
}

export function ErrorState({ error, onRetry, title = "Something went wrong" }: { error: unknown; onRetry?: () => void; title?: string }) {
  return (
    <div className="state state-error" role="alert">
      <div className="state-icon">
        <AlertTriangle size={24} />
      </div>
      <h3>{title}</h3>
      <p>{errorMessage(error)}</p>
      {onRetry && (
        <button className="btn sm" onClick={onRetry}>
          <RotateCw size={15} /> Try again
        </button>
      )}
    </div>
  );
}

export function InlineError({ error, onRetry }: { error: unknown; onRetry?: () => void }) {
  return (
    <div className="inline-error" role="alert">
      <AlertTriangle size={18} />
      <span style={{ flex: 1 }}>{errorMessage(error)}</span>
      {onRetry && (
        <button className="btn sm danger" onClick={onRetry}>
          Retry
        </button>
      )}
    </div>
  );
}

export function Empty({ icon: Icon, title, children }: { icon: LucideIcon; title: string; children?: React.ReactNode }) {
  return (
    <div className="state">
      <div className="state-icon">
        <Icon size={24} />
      </div>
      <h3>{title}</h3>
      {children}
    </div>
  );
}

export function RowSkeleton({ count = 8 }: { count?: number }) {
  return (
    <div className="row">
      <div className="row-head">
        <div className="skeleton" style={{ width: 180, height: 22 }} />
      </div>
      <div className="row-track">
        {Array.from({ length: count }, (_, i) => (
          <div key={i} className="card">
            <div className="card-art skeleton" />
          </div>
        ))}
      </div>
    </div>
  );
}

export function GridSkeleton({ count = 18 }: { count?: number }) {
  return (
    <div className="grid">
      {Array.from({ length: count }, (_, i) => (
        <div key={i} className="card">
          <div className="card-art skeleton" />
          <div className="skeleton" style={{ height: 14, marginTop: 10, width: "70%" }} />
        </div>
      ))}
    </div>
  );
}
