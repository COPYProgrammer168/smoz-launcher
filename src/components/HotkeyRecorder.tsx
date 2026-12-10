import { useEffect, useState } from "react";
import { Keyboard, X } from "lucide-react";

interface HotkeyRecorderProps {
  value: string;
  onChange: (value: string) => void;
  disabled?: boolean;
  allowClear?: boolean;
  placeholder?: string;
}

const MODIFIER_CODES = new Set([
  "ControlLeft",
  "ControlRight",
  "AltLeft",
  "AltRight",
  "ShiftLeft",
  "ShiftRight",
  "MetaLeft",
  "MetaRight",
]);

const NAMED_KEYS: Record<string, string> = {
  Space: "Space",
  Tab: "Tab",
  Enter: "Enter",
  Backspace: "Backspace",
  Delete: "Delete",
  Insert: "Insert",
  Home: "Home",
  End: "End",
  PageUp: "PageUp",
  PageDown: "PageDown",
  ArrowUp: "Up",
  ArrowDown: "Down",
  ArrowLeft: "Left",
  ArrowRight: "Right",
  PrintScreen: "PrintScreen",
  ScrollLock: "ScrollLock",
  CapsLock: "CapsLock",
  NumLock: "NumLock",
  Minus: "-",
  Equal: "=",
  BracketLeft: "[",
  BracketRight: "]",
  Backslash: "\\",
  Semicolon: ";",
  Quote: "'",
  Comma: ",",
  Period: ".",
  Slash: "/",
  Backquote: "`",
};

function keyFromCode(code: string): string | null {
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (/^Numpad[0-9]$/.test(code)) return `Num${code.slice(6)}`;
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) return code;
  if (code === "NumpadAdd") return "NumAdd";
  if (code === "NumpadSubtract") return "NumSubtract";
  if (code === "NumpadMultiply") return "NumMultiply";
  if (code === "NumpadDivide") return "NumDivide";
  if (code === "NumpadDecimal") return "NumDecimal";
  if (code === "NumpadEnter") return "NumEnter";
  if (code === "NumpadEqual") return "NumEqual";
  return NAMED_KEYS[code] ?? null;
}

function modifiersFromEvent(event: KeyboardEvent): string[] {
  const mods: string[] = [];
  if (event.ctrlKey) mods.push("Ctrl");
  if (event.altKey) mods.push("Alt");
  if (event.shiftKey) mods.push("Shift");
  if (event.metaKey) mods.push("Super");
  return mods;
}

function displayPart(part: string): string {
  if (part === "Super") return "Win";
  if (part === "Control") return "Ctrl";
  return part;
}

export default function HotkeyRecorder({
  value,
  onChange,
  disabled = false,
  allowClear = false,
  placeholder = "Click to record",
}: HotkeyRecorderProps) {
  const [recording, setRecording] = useState(false);
  const [preview, setPreview] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!recording) return;
    const onKeyDown = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") {
        setRecording(false);
        setPreview([]);
        setError(null);
        return;
      }
      if (event.repeat) return;
      const mods = modifiersFromEvent(event);
      if (MODIFIER_CODES.has(event.code)) {
        setPreview(mods);
        setError(null);
        return;
      }
      const key = keyFromCode(event.code);
      if (!key) {
        setError("That key is not supported. Try a letter, number, F-key or arrow.");
        return;
      }
      if (mods.length === 0) {
        setPreview([key]);
        setError("Include Ctrl, Alt, Shift or Win in the combination.");
        return;
      }
      onChange([...mods, key].join("+"));
      setRecording(false);
      setPreview([]);
      setError(null);
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [recording, onChange]);

  const parts = (recording ? preview.join("+") : value).split("+").filter(Boolean);

  return (
    <div>
      <div className="flex items-center gap-2">
        <button
          type="button"
          disabled={disabled}
          onClick={() => {
            setRecording((current) => !current);
            setPreview([]);
            setError(null);
          }}
          className={`flex min-h-10 flex-1 items-center justify-between gap-3 rounded-[4px] border px-3 py-2 text-left transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${
            recording
              ? "border-[color:var(--accent-soft)]/70 bg-[color:var(--accent-soft)]/10"
              : "border-[color:var(--border-gold)] bg-white/[0.035] hover:border-[color:var(--accent-soft)]/45"
          }`}
        >
          {parts.length > 0 ? (
            <span className="flex flex-wrap items-center gap-1.5">
              {parts.map((part, index) => (
                <kbd
                  key={`${part}-${index}`}
                  className="rounded-[3px] border border-[color:var(--border-gold)] bg-white/[0.06] px-1.5 py-0.5 font-hud text-[11px] font-semibold uppercase tracking-[0.1em] text-white"
                >
                  {displayPart(part)}
                </kbd>
              ))}
            </span>
          ) : (
            <span className="font-hud text-[11px] uppercase tracking-[0.14em] text-hud-muted">
              {recording ? "Press keys..." : placeholder}
            </span>
          )}
          <span className="shrink-0 font-hud text-[10px] uppercase tracking-[0.12em] text-hud-muted">
            {recording ? "Esc to cancel" : <Keyboard size={15} />}
          </span>
        </button>
        {allowClear && value && (
          <button
            type="button"
            disabled={disabled}
            aria-label="Clear hotkey"
            onClick={() => onChange("")}
            className="grid h-10 w-10 shrink-0 place-items-center rounded-[4px] border border-[color:var(--border-gold)] text-hud-muted transition-colors hover:border-[color:var(--accent-soft)]/45 hover:text-white disabled:cursor-not-allowed disabled:opacity-50"
          >
            <X size={14} />
          </button>
        )}
      </div>
      {error && (
        <p className="mt-1.5 font-hud text-[10px] uppercase tracking-[0.12em] text-red-300">
          {error}
        </p>
      )}
    </div>
  );
}
