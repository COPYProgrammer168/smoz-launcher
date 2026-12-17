import { useId, useMemo } from "react";
import type { CSSProperties } from "react";
import { cn } from "../../lib/cn";

interface RangeSliderProps {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  /** Formats the live value shown on the right, e.g. "108%". */
  formatValue?: (value: number) => string;
  onChange: (value: number) => void;
  /** Fired on pointer/key release, for persistence without spamming saves. */
  onCommit?: (value: number) => void;
  /** Value restored by double-clicking the slider. */
  defaultValue?: number;
  /** Disable the double-click reset (e.g. HUD offsets). */
  allowReset?: boolean;
  className?: string;
  ariaLabel?: string;
}

export default function RangeSlider({
  label,
  value,
  min,
  max,
  step = 1,
  formatValue,
  onChange,
  onCommit,
  defaultValue,
  allowReset = true,
  className,
  ariaLabel,
}: RangeSliderProps) {
  const id = useId();
  const fill = useMemo(() => {
    if (max === min) return 0;
    return ((value - min) / (max - min)) * 100;
  }, [value, min, max]);
  const display = formatValue ? formatValue(value) : String(value);

  return (
    <div className={cn("ui-range", className)}>
      <label className="ui-range__label" htmlFor={id}>
        {label}
      </label>
      <input
        id={id}
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        aria-label={ariaLabel ?? label}
        style={{ "--fill": `${fill}%` } as CSSProperties}
        onChange={(event) => onChange(Number(event.currentTarget.value))}
        onPointerUp={(event) => onCommit?.(Number(event.currentTarget.value))}
        onKeyUp={(event) => onCommit?.(Number(event.currentTarget.value))}
        onBlur={(event) => onCommit?.(Number(event.currentTarget.value))}
        onDoubleClick={() => {
          if (allowReset && defaultValue !== undefined) {
            onChange(defaultValue);
            onCommit?.(defaultValue);
          }
        }}
      />
      <output className="ui-range__value" htmlFor={id}>
        {display}
      </output>
    </div>
  );
}
