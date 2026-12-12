import { useCallback, useEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, MouseEvent as ReactMouseEvent } from "react";
import { createPortal } from "react-dom";
import {
  Check,
  ChevronLeft,
  Ellipsis,
  FolderOpen,
  LoaderCircle,
  Pencil,
  Play,
  Plus,
  Star,
  Trash2,
} from "lucide-react";
import { db, type Collection, type Game } from "../lib/db";
import { cn } from "../lib/cn";
import { artUrl, formatClock, formatDuration, formatRelative, initials } from "../lib/format";
import Button from "./ui/Button";
import CoverMedia from "./CoverMedia";

interface GameCardProps {
  game: Game;
  selected: boolean;
  playTime: number;
  playing: boolean;
  elapsed: number;
  onSelect: () => void;
  onPlay: () => void;
  onEdit: () => void;
  onFavorite: () => void;
  onRemove: () => void;
}

export default function GameCard({
  game,
  selected,
  playTime,
  playing,
  elapsed,
  onSelect,
  onPlay,
  onEdit,
  onFavorite,
  onRemove,
}: GameCardProps) {
  const cover = artUrl(game.coverPath ?? game.bannerPath);
  const [menuOpen, setMenuOpen] = useState(false);
  const [menuPos, setMenuPos] = useState({ top: 0, left: 0 });
  const [menuView, setMenuView] = useState<"root" | "collections">("root");
  const [collections, setCollections] = useState<Collection[] | null>(null);
  const [addedId, setAddedId] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const noticeTimer = useRef<number | undefined>(undefined);

  const launchFromCard = useCallback(() => {
    onPlay();
  }, [onPlay]);

  const showNotice = useCallback((text: string) => {
    setNotice(text);
    if (noticeTimer.current) window.clearTimeout(noticeTimer.current);
    noticeTimer.current = window.setTimeout(() => setNotice(null), 3000);
  }, []);

  useEffect(
    () => () => {
      if (noticeTimer.current) window.clearTimeout(noticeTimer.current);
    },
    [],
  );

  const positionMenu = useCallback(() => {
    const rect = triggerRef.current?.getBoundingClientRect();
    if (!rect) return;
    const width = 228;
    setMenuPos({
      top: Math.max(8, Math.min(rect.bottom + 8, window.innerHeight - 300)),
      left: Math.max(8, Math.min(rect.left, window.innerWidth - width - 8)),
    });
  }, []);

  const showMenu = () => {
    positionMenu();
    setMenuView("root");
    setAddedId(null);
    setCollections(null);
    setMenuOpen(true);
    window.requestAnimationFrame(() => {
      menuRef.current?.querySelector<HTMLElement>('[role="menuitem"]')?.focus();
    });
  };

  const openMenu = (event: ReactMouseEvent<HTMLButtonElement>) => {
    event.stopPropagation();
    showMenu();
  };

  const closeMenu = useCallback((restoreFocus = false) => {
    setMenuOpen(false);
    if (restoreFocus) triggerRef.current?.focus();
  }, []);

  useEffect(() => {
    if (!menuOpen) return;
    const onPointerDown = (event: MouseEvent) => {
      const target = event.target as Node;
      if (menuRef.current?.contains(target) || triggerRef.current?.contains(target)) return;
      closeMenu();
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") closeMenu(true);
    };
    const onReflow = () => positionMenu();
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    window.addEventListener("resize", onReflow);
    window.addEventListener("scroll", onReflow, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("resize", onReflow);
      window.removeEventListener("scroll", onReflow, true);
    };
  }, [menuOpen, closeMenu, positionMenu]);

  useEffect(() => {
    if (!menuOpen || menuView !== "collections" || collections !== null) return;
    db.listCollections()
      .then(setCollections)
      .catch(() => setCollections([]));
  }, [menuOpen, menuView, collections]);

  useEffect(() => {
    if (!confirmOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setConfirmOpen(false);
        triggerRef.current?.focus();
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, [confirmOpen]);

  const onMenuKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const items = Array.from(
      menuRef.current?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [],
    );
    const index = items.indexOf(document.activeElement as HTMLElement);
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (!items.length) return;
      const delta = event.key === "ArrowDown" ? 1 : -1;
      items[(index + delta + items.length) % items.length]?.focus();
    } else if (event.key === "Home") {
      event.preventDefault();
      items[0]?.focus();
    } else if (event.key === "End") {
      event.preventDefault();
      items[items.length - 1]?.focus();
    }
  };

  const openLocation = async () => {
    closeMenu();
    try {
      await db.openGameLocation(game.id);
    } catch {
      showNotice("Could not open the file location.");
    }
  };

  const addToCollection = async (collection: Collection) => {
    try {
      await db.addGameToCollection(game.id, collection.id);
      setAddedId(collection.id);
    } catch {
      showNotice("Could not add the game to that collection.");
    }
  };

  const menuItemClass = (danger = false) =>
    cn(
      "flex w-full items-center gap-2.5 rounded-[8px] px-2.5 py-2 text-left font-hud text-[13px] tracking-[0.03em] transition-colors",
      danger
        ? "text-[#FF8C9A] hover:bg-[#E5384F]/15 hover:text-[#FFB3BC]"
        : "text-hud-muted hover:bg-[color:var(--accent-soft)]/10 hover:text-[color:var(--accent-soft)]",
    );

  return (
    <article
      role="button"
      tabIndex={0}
      aria-label={`${game.name}. Press Enter to play.`}
      aria-pressed={selected}
      onClick={() => onSelect()}
      onDoubleClick={() => {
        if (!playing) launchFromCard();
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape" && menuOpen) {
          event.stopPropagation();
          closeMenu(true);
          return;
        }
        if (event.target !== event.currentTarget) return;
        if (event.key === "Enter") {
          event.preventDefault();
          if (!playing) launchFromCard();
        } else if (event.key === " ") {
          event.preventDefault();
          onSelect();
        }
      }}
      className={cn(
        "game-card group relative flex cursor-pointer flex-col rounded-[12px] border bg-deep",
        selected && "is-selected",
        menuOpen && "is-menu-open z-30",
      )}
    >
      <div className="game-card-cover relative aspect-[3/4] w-full">
        {cover ? (
          <CoverMedia
            src={cover}
            className="game-card-cover-img h-full w-full object-cover"
          />
        ) : (
          <div className="grid h-full w-full place-items-center bg-gradient-to-br from-panel to-void">
            <span className="font-display text-2xl tracking-[0.2em] text-[color:var(--accent-soft)]/50">
              {initials(game.name)}
            </span>
          </div>
        )}

        <div className="game-card-dim pointer-events-none absolute inset-0 bg-black/35" />
        <div className="pointer-events-none absolute inset-0 bg-gradient-to-t from-black/90 via-black/20 to-transparent" />

        <button
          ref={triggerRef}
          type="button"
          aria-label={`Options for ${game.name}`}
          aria-haspopup="menu"
          aria-expanded={menuOpen}
          title="Game options"
          onClick={openMenu}
          onKeyDown={(event) => {
            if (event.key === "Enter" || event.key === " ") {
              event.preventDefault();
              event.stopPropagation();
              showMenu();
            }
          }}
          onDoubleClick={(event) => event.stopPropagation()}
          className="game-card-quick absolute left-2 top-2 z-20 grid h-8 w-8 place-items-center rounded-full border border-[color:var(--border-gold)] bg-black/45 text-white/80 backdrop-blur-md transition-colors hover:border-[color:var(--accent-soft)]/60 hover:text-[color:var(--accent-soft)]"
        >
          <Ellipsis size={16} />
        </button>

        <button
          type="button"
          aria-label={game.isFavorite ? "Remove from favorites" : "Add to favorites"}
          aria-pressed={game.isFavorite}
          title={game.isFavorite ? "Remove from favorites" : "Add to favorites"}
          onClick={(event) => {
            event.stopPropagation();
            onFavorite();
          }}
          onDoubleClick={(event) => event.stopPropagation()}
          className="absolute right-2 top-2 z-20 grid h-8 w-8 place-items-center rounded-full border border-[color:var(--border-gold)] bg-black/40 backdrop-blur-md transition-colors hover:border-[color:var(--accent-soft)]/60"
        >
          <Star
            size={15}
            fill={game.isFavorite ? "currentColor" : "none"}
            className={cn(
              "transition-colors",
              game.isFavorite
                ? "text-[color:var(--accent-soft)] drop-shadow-[0_0_6px_rgba(255,212,121,0.55)]"
                : "text-white/70 hover:text-[color:var(--accent-soft)]",
            )}
          />
        </button>

        <div className="game-card-actions absolute inset-0 z-10 flex items-center justify-center">
          {playing ? (
            <div className="flex items-center gap-2 rounded-full border border-[color:var(--accent-soft)]/45 bg-black/70 px-4 py-2 font-hud text-[12px] uppercase tracking-[0.16em] text-[color:var(--accent-soft)] backdrop-blur-md">
              <span className="status-pulse h-1.5 w-1.5 rounded-full bg-[color:var(--accent-soft)]" />
              Playing
              <span className="font-mono tracking-normal text-white/80">
                {formatClock(elapsed)}
              </span>
            </div>
          ) : (
            <button
              type="button"
              aria-label={`Play ${game.name}`}
              title={`Play ${game.name}`}
              onClick={(event) => {
                event.stopPropagation();
                onPlay();
              }}
              onDoubleClick={(event) => event.stopPropagation()}
              className="game-card-play grid h-16 w-16 place-items-center rounded-full"
            >
              <Play size={24} fill="currentColor" className="ml-0.5" />
            </button>
          )}
        </div>

        <div className="pointer-events-none absolute inset-x-0 bottom-0 z-[5] p-3 pt-10">
          <h3 className="truncate font-hud text-[13px] font-semibold tracking-[0.03em] text-white">
            {game.name}
          </h3>
          <p className="mt-0.5 truncate font-hud text-[12px] tracking-[0.02em] text-hud-muted">
            {formatDuration(playTime)} · {formatRelative(game.lastPlayed)}
          </p>
        </div>

        {notice && (
          <div
            role="status"
            aria-live="polite"
            className="absolute inset-x-3 bottom-16 z-30 rounded-[8px] border border-[color:var(--border-gold)] bg-deep/95 px-3 py-2 text-center font-hud text-[12px] text-hud-text shadow-lg backdrop-blur-md"
          >
            {notice}
          </div>
        )}
      </div>

      {menuOpen &&
        createPortal(
          <div
            ref={menuRef}
            id={`game-menu-${game.id}`}
            role="menu"
            aria-label={`${game.name} actions`}
            tabIndex={-1}
            style={{ position: "fixed", top: menuPos.top, left: menuPos.left, width: 228 }}
            onKeyDown={onMenuKeyDown}
            className="game-card-menu glass-panel z-[1000] rounded-[12px] p-1.5"
          >
            {menuView === "root" ? (
              <>
                <button
                  type="button"
                  role="menuitem"
                  className={menuItemClass()}
                  onClick={() => {
                    closeMenu();
                    onEdit();
                  }}
                >
                  <Pencil size={14} />
                  Edit
                </button>
                <button
                  type="button"
                  role="menuitem"
                  className={menuItemClass()}
                  onClick={() => {
                    setMenuView("collections");
                    setAddedId(null);
                    window.requestAnimationFrame(() => {
                      menuRef.current?.querySelector<HTMLElement>('[role="menuitem"]')?.focus();
                    });
                  }}
                >
                  <Plus size={14} />
                  Add to collection
                  <ChevronLeft size={14} className="ml-auto rotate-180" />
                </button>
                <button
                  type="button"
                  role="menuitem"
                  className={menuItemClass()}
                  onClick={() => void openLocation()}
                >
                  <FolderOpen size={14} />
                  Open file location
                </button>
                <div className="my-1.5 h-px bg-[color:var(--border-gold)]" />
                <button
                  type="button"
                  role="menuitem"
                  className={menuItemClass(true)}
                  onClick={() => {
                    closeMenu();
                    setConfirmOpen(true);
                  }}
                >
                  <Trash2 size={14} />
                  Remove from library
                </button>
              </>
            ) : (
              <>
                <div className="flex items-center gap-2 px-1 pb-1">
                  <button
                    type="button"
                    role="menuitem"
                    aria-label="Back to game actions"
                    className="grid h-7 w-7 place-items-center rounded-[6px] text-hud-muted transition-colors hover:bg-[color:var(--accent-soft)]/10 hover:text-[color:var(--accent-soft)]"
                    onClick={() => setMenuView("root")}
                  >
                    <ChevronLeft size={14} />
                  </button>
                  <span className="font-hud text-[12px] uppercase tracking-[0.18em] text-[color:var(--accent-soft)]">
                    Add to collection
                  </span>
                </div>
                <div className="mb-1 h-px bg-[color:var(--border-gold)]" />
                {collections === null ? (
                  <div className="flex items-center gap-2 px-2.5 py-2 font-hud text-[12px] text-hud-muted">
                    <LoaderCircle size={14} className="animate-spin" />
                    Loading collections
                  </div>
                ) : collections.length === 0 ? (
                  <p className="px-2.5 py-2 font-hud text-[12px] text-hud-muted">
                    No collections yet.
                  </p>
                ) : (
                  collections.map((collection) => (
                    <button
                      key={collection.id}
                      type="button"
                      role="menuitem"
                      className={menuItemClass()}
                      onClick={() => void addToCollection(collection)}
                    >
                      <span className="min-w-0 flex-1 truncate">{collection.name}</span>
                      {addedId === collection.id && (
                        <Check size={14} className="text-[color:var(--accent-soft)]" />
                      )}
                    </button>
                  ))
                )}
              </>
            )}
          </div>,
          document.body,
        )}

      {confirmOpen &&
        createPortal(
          <div
            className="fixed inset-0 z-[1000] grid place-items-center bg-black/65 p-6 backdrop-blur-sm"
            onMouseDown={(event) => {
              if (event.target === event.currentTarget) setConfirmOpen(false);
            }}
          >
            <div
              role="alertdialog"
              aria-modal="true"
              aria-labelledby={`remove-title-${game.id}`}
              className="glass-panel w-full max-w-sm rounded-[12px] p-5"
            >
              <p className="font-hud text-[12px] uppercase tracking-[0.24em] text-[color:var(--accent-soft)]">
                Remove from library
              </p>
              <h2
                id={`remove-title-${game.id}`}
                className="mt-2 font-display text-lg tracking-[0.06em] text-white"
              >
                Remove {game.name}?
              </h2>
              <p className="mt-2 text-sm leading-relaxed text-hud-muted">
                This only removes the game from SMOZ Launcher. It does <span className="text-white">NOT</span>{" "}
                delete any game files.
              </p>
              <div className="mt-5 flex justify-end gap-2">
                <Button variant="secondary" size="sm" autoFocus onClick={() => {
                  setConfirmOpen(false);
                  triggerRef.current?.focus();
                }}>
                  Cancel
                </Button>
                <Button
                  variant="danger"
                  size="sm"
                  icon={<Trash2 size={13} />}
                  onClick={() => {
                    setConfirmOpen(false);
                    onRemove();
                  }}
                >
                  Remove
                </Button>
              </div>
            </div>
          </div>,
          document.body,
        )}
    </article>
  );
}
