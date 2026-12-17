import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { ChevronDown, RotateCcw, X } from "lucide-react";
import Button from "../../components/ui/Button";
import RangeSlider from "../../components/ui/RangeSlider";
import SegmentedControl, {
  type SegmentedOption,
} from "../../components/ui/SegmentedControl";
import SectionHeader from "../../components/ui/SectionHeader";
import {
  FILTER_NEUTRAL,
  FILTER_PRESETS,
  filterSettingsEqual,
  getFilterState,
  isFilterNeutral,
  presetSettings,
  resetFilterSettings,
  setFilterPanelOpen,
  setFilterSettings,
  type FilterPreset,
  type FilterSettings,
  type FilterSliderKey,
  type FilterState,
} from "../../lib/filter";
import PanelBorderFx from "./PanelBorderFx";
import { usePanelWindow } from "./usePanelWindow";

const PANEL_LABEL = "filter";

const PRESET_OPTIONS: SegmentedOption<FilterPreset>[] = (
  ["default", "vivid", "fps", "night", "warm", "cinematic", "custom"] as FilterPreset[]
).map((preset) => ({
  value: preset,
  label: preset === "custom" ? "Custom" : FILTER_PRESETS[preset as keyof typeof FILTER_PRESETS].label,
}));

type SliderSpec = {
  key: FilterSliderKey;
  label: string;
  min: number;
  max: number;
  neutral: number;
  format: (value: number) => string;
  tooltip: string;
};

const SLIDERS: SliderSpec[] = [
  {
    key: "brightness",
    label: "Brightness",
    min: -100,
    max: 100,
    neutral: 0,
    format: (value) => `${value > 0 ? "+" : ""}${value}`,
    tooltip: "Overall black level. Double-click to reset.",
  },
  {
    key: "contrast",
    label: "Contrast",
    min: 50,
    max: 150,
    neutral: 100,
    format: (value) => `${value}%`,
    tooltip: "Distance between shadows and highlights. Double-click to reset.",
  },
  {
    key: "saturation",
    label: "Saturation",
    min: 0,
    max: 200,
    neutral: 100,
    format: (value) => `${value}%`,
    tooltip: "Color intensity. Double-click to reset.",
  },
  {
    key: "gamma",
    label: "Gamma",
    min: 50,
    max: 200,
    neutral: 100,
    format: (value) => `${value}%`,
    tooltip: "Midtone curve. Double-click to reset.",
  },
  {
    key: "temperature",
    label: "Temperature",
    min: -100,
    max: 100,
    neutral: 0,
    format: (value) => `${value > 0 ? "+" : ""}${value}K`,
    tooltip: "Warm (positive) or cool (negative) tint. Double-click to reset.",
  },
  {
    key: "tint",
    label: "Tint",
    min: -100,
    max: 100,
    neutral: 0,
    format: (value) => `${value > 0 ? "+" : ""}${value}`,
    tooltip: "Green / magenta balance. Double-click to reset.",
  },
];

function applyState(next: FilterState): FilterSettings {
  return { ...next.settings, enabled: true };
}

export default function GameFilterPanel() {
  const headerRef = useRef<HTMLElement>(null);
  usePanelWindow(PANEL_LABEL, headerRef);

  const [draft, setDraft] = useState<FilterSettings>(FILTER_NEUTRAL);
  const [applied, setApplied] = useState<FilterSettings>(FILTER_NEUTRAL);
  const [engine, setEngine] = useState<FilterState["engine"]>("off");
  const [message, setMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [diagnosticsOpen, setDiagnosticsOpen] = useState(false);

  const dirty = useMemo(() => !filterSettingsEqual(draft, applied), [draft, applied]);

  useEffect(() => {
    let disposed = false;
    void listen<FilterState>("filter-state", (event) => {
      if (disposed) return;
      const next = applyState(event.payload);
      setApplied(next);
      setEngine(event.payload.engine);
      setMessage(event.payload.message);
    }).then((unlisten) => {
      if (disposed) unlisten();
    });
    void listen<boolean>("filter-panel", (event) => {
      if (!event.payload) {
        setDraft(applied);
      }
    }).then((unlisten) => {
      if (disposed) unlisten();
    });
    void getFilterState()
      .then((state) => {
        if (disposed) return;
        const next = applyState(state);
        setApplied(next);
        setDraft(next);
        setEngine(state.engine);
        setMessage(state.message);
      })
      .catch((error: unknown) => {
        if (!disposed) setMessage(`Could not load filter settings: ${String(error)}`);
      });
    return () => {
      disposed = true;
    };
    // `applied` is read only to reset the draft when the panel closes; adding
    // it would re-subscribe on every apply. The stale read is harmless.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const updateSlider = useCallback((key: FilterSliderKey, value: number) => {
    setDraft((current) => ({
      ...current,
      preset: "custom",
      [key]: value,
    }));
  }, []);

  const choosePreset = useCallback((preset: FilterPreset) => {
    if (preset === "custom") {
      setDraft((current) => ({ ...current, preset: "custom" }));
      return;
    }
    setDraft(presetSettings(preset));
  }, []);

  const apply = useCallback(async () => {
    if (busy) return;
    setBusy(true);
    try {
      const state = await setFilterSettings({ ...draft, enabled: true });
      const next = applyState(state);
      setApplied(next);
      setDraft(next);
      setEngine(state.engine);
      setMessage(state.message ?? "Filter applied.");
    } catch (error) {
      setMessage(`Could not apply filter: ${String(error)}`);
    } finally {
      setBusy(false);
    }
  }, [busy, draft]);

  const reset = useCallback(async () => {
    if (busy) return;
    setBusy(true);
    try {
      const state = await resetFilterSettings();
      const next = applyState(state);
      setApplied(next);
      setDraft(next);
      setEngine(state.engine);
      setMessage("Filter reset to default.");
    } catch (error) {
      setMessage(`Could not reset filter: ${String(error)}`);
    } finally {
      setBusy(false);
    }
  }, [busy]);

  const close = useCallback(() => {
    setDraft(applied);
    void setFilterPanelOpen(false).catch((error: unknown) => {
      setMessage(`Could not close filter: ${String(error)}`);
    });
  }, [applied]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        close();
      } else if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
        event.preventDefault();
        void apply();
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, [apply, close]);

  const statusText = dirty ? "Unsaved changes" : "Applied";
  const engineLabel =
    engine === "magnifier" ? "GPU compositor" : engine === "display_lut" ? "Display LUT" : "Inactive";

  return (
    <div className="overlay-panel-shell">
      <PanelBorderFx />
      <main
        className="overlay-panel"
        aria-label="SMOZ game filter"
        role="dialog"
        aria-modal="false"
      >
        <header className="overlay-panel__header" ref={headerRef}>
          <div>
            <span className="overlay-panel__kicker">SMOZ // FILTER</span>
            <h1 className="overlay-panel__title">SMOZ // GAME FILTER</h1>
          </div>
          <button
            type="button"
            className="ui-icon-button"
            aria-label="Close game filter"
            title="Close (Esc)"
            onClick={close}
          >
            <X size={16} />
          </button>
        </header>

        <div className="overlay-panel__body">
          <p className={`overlay-panel__message${message?.toLowerCase().includes("could not") ? " is-error" : ""}`} role="status" aria-live="polite">
            {message ?? ""}
          </p>

          <SegmentedControl
            ariaLabel="Filter preset"
            options={PRESET_OPTIONS}
            value={draft.preset}
            onChange={choosePreset}
          />

          <SectionHeader>Color</SectionHeader>

          {SLIDERS.map((slider) => (
            <div key={slider.key} title={slider.tooltip}>
              <RangeSlider
                label={slider.label}
                value={draft[slider.key]}
                min={slider.min}
                max={slider.max}
                defaultValue={slider.neutral}
                formatValue={slider.format}
                onChange={(value) => updateSlider(slider.key, value)}
              />
            </div>
          ))}

          <details
            className="filter-diagnostics"
            open={diagnosticsOpen}
            onToggle={(event) => setDiagnosticsOpen(event.currentTarget.open)}
          >
            <summary>
              <ChevronDown size={12} className="filter-diagnostics__chevron" aria-hidden="true" />
              Diagnostics
            </summary>
            <dl className="filter-diagnostics__grid">
              <dt>engine</dt>
              <dd>{engineLabel}</dd>
              <dt>preset</dt>
              <dd>{draft.preset}</dd>
              <dt>brightness</dt>
              <dd>{draft.brightness}</dd>
              <dt>contrast</dt>
              <dd>{draft.contrast}</dd>
              <dt>saturation</dt>
              <dd>{draft.saturation}</dd>
              <dt>gamma</dt>
              <dd>{draft.gamma}</dd>
              <dt>temperature</dt>
              <dd>{draft.temperature}</dd>
              <dt>tint</dt>
              <dd>{draft.tint}</dd>
              <dt>neutral</dt>
              <dd>{isFilterNeutral(draft) ? "yes" : "no"}</dd>
            </dl>
          </details>
        </div>

        <footer className="overlay-panel__footer">
          <span className={`overlay-panel__status ${dirty ? "is-dirty" : "is-applied"}`}>
            {statusText}
          </span>
          <div className="overlay-panel__actions">
            <Button
              variant="danger-ghost"
              size="sm"
              icon={<RotateCcw size={13} />}
              onClick={() => void reset()}
              disabled={busy}
            >
              Reset
            </Button>
            <Button
              variant="primary"
              size="sm"
              onClick={() => void apply()}
              disabled={busy || !dirty}
              title="Apply filter (Ctrl+Enter)"
            >
              Apply
            </Button>
          </div>
        </footer>
      </main>
    </div>
  );
}
