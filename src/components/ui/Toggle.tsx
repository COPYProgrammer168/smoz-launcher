import type { ReactNode } from "react";
import { cn } from "../../lib/cn";

interface ToggleProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: ReactNode;
  disabled?: boolean;
  className?: string;
}

/**
 * Themed switch. Uses a native button with `role="switch"` so it is
 * keyboard operable and announced correctly by screen readers.
 */
export default function Toggle({ checked, onChange, label, disabled = false, className }: ToggleProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      disabled={disabled}
      className={cn("ui-toggle", className)}
      onClick={() => onChange(!checked)}
    >
      <span className="ui-toggle__label">{label}</span>
      <span className="ui-toggle__track" aria-hidden="true">
        <span className="ui-toggle__thumb" />
      </span>
    </button>
  );
}
