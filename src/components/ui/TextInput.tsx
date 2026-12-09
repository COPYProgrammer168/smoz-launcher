import type { InputHTMLAttributes, ReactNode } from "react";
import { cn } from "../../lib/cn";

interface TextInputProps extends InputHTMLAttributes<HTMLInputElement> {
  icon?: ReactNode;
  wrapClassName?: string;
}

export default function TextInput({
  icon,
  className,
  wrapClassName,
  ...props
}: TextInputProps) {
  return (
    <div className={cn("ui-input-wrap", wrapClassName)}>
      {icon && <span className="ui-input-icon">{icon}</span>}
      <input
        className={cn("ui-input", icon ? "ui-input--with-icon" : undefined, className)}
        {...props}
      />
    </div>
  );
}
