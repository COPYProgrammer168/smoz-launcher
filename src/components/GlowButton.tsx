import type { ButtonHTMLAttributes, ReactNode } from "react";
import Button, { type ButtonVariant } from "./ui/Button";

interface GlowButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: "primary" | "violet" | "ghost";
  size?: "sm" | "md" | "lg";
  icon?: ReactNode;
}

const variantMap: Record<NonNullable<GlowButtonProps["variant"]>, ButtonVariant> = {
  primary: "primary",
  violet: "danger",
  ghost: "ghost",
};

export default function GlowButton({ variant = "primary", ...props }: GlowButtonProps) {
  return <Button variant={variantMap[variant]} {...props} />;
}
