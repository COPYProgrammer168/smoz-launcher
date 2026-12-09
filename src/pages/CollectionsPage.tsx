import { useState, useEffect } from "react";
import { Plus as PlusIcon } from "lucide-react";
import GlowButton from "../components/GlowButton";
import GlassCard from "../components/GlassCard";
import HudFrame from "../components/HudFrame";
import { db, type Collection } from "../lib/db";

export default function CollectionsPage() {
  const [collections, setCollections] = useState<Collection[]>([]);
  const [selectedCollection, setSelectedCollection] = useState<Collection | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    void loadCollections();
  }, []);

  const loadCollections = async () => {
    try {
      const list = await db.listCollections();
      setCollections(list);
    } catch {
      setError("Could not load collections.");
    }
  };

  useEffect(() => {
    void loadCollections();
  }, [collections.length]);

  return (
    <section className="mx-auto flex min-h-full max-w-3xl flex-col justify-center py-6">
      <header>
        <p className="font-hud text-[12px] uppercase tracking-[0.4em] text-[color:var(--accent-soft)]">
          Collections
        </p>
        <h1 className="mt-2 font-display text-3xl tracking-[0.12em] text-white">My Collections</h1>
      </header>

      {error && (
        <p className="mt-4 border-l-2 border-red-500/60 pl-3 font-hud text-[12px] text-red-300">
          {error}
        </p>
      )}

      <HudFrame label="collections // list" className="mt-4 p-3">
        <GlassCard className="p-6">
          {collections.length === 0 ? (
            <p className="text-hud-muted/60">No collections yet. Create one above.</p>
          ) : (
            <div className="space-y-3">
              {collections.map((collection) => (
                <GlassCard
                  key={collection.id}
                  className="p-4 rounded-[12px] border border-[color:var(--border-gold)] cursor-pointer hover:border-[color:var(--accent-soft)]/50 transition"
                  onClick={() => setSelectedCollection(collection)}
                >
                  <div className="flex items-center gap-3">
                    <PlusIcon size={12} className="text-[color:var(--accent-soft)]" />
                    <span className="font-hud text-[12px] uppercase tracking-[0.16em] text-white/80">
                      {collection.name}
                    </span>
                  </div>
                  <p className="font-hud text-[12px] text-hud-muted/60">
                    {collection.name}
                  </p>
                </GlassCard>
              ))}
            </div>
          )}
        </GlassCard>
      </HudFrame>

      {selectedCollection && (
        <GlassCard className="p-6">
          <h2 className="font-display text-xl tracking-[0.1em] text-white mb-4">
            {selectedCollection.name}
          </h2>
          <div className="flex items-center gap-3">
            <GlowButton size="sm" onClick={() => setSelectedCollection(null)}>
              Close
            </GlowButton>
          </div>
        </GlassCard>
      )}
    </section>
  );
}