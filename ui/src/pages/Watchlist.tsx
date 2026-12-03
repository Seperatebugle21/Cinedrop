import { Bookmark } from "lucide-react";
import { Link } from "react-router-dom";
import { useList } from "../api/hooks";
import { Card } from "../components/Card";
import { Empty, ErrorState, GridSkeleton } from "../components/States";

export function WatchlistPage() {
  const list = useList("watchlist");
  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1 className="page-title">Watchlist</h1>
          <p className="page-sub">Everything you saved to watch later.</p>
        </div>
      </div>
      {list.error && <ErrorState error={list.error} onRetry={() => list.refetch()} />}
      {list.isLoading && <GridSkeleton />}
      {list.data?.length === 0 && (
        <Empty icon={Bookmark} title="Your watchlist is empty">
          <p>
            Use the bookmark button on any title to save it here. <Link to="/discover" style={{ textDecoration: "underline" }}>Discover something</Link>.
          </p>
        </Empty>
      )}
      <div className="grid">
        {list.data?.map((m) => (
          <Card key={m.id} item={m} />
        ))}
      </div>
    </div>
  );
}
