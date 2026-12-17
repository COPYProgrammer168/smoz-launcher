/**
 * Single shared style entry for EVERY window (main launcher, HUD, Quick
 * settings, Game Filter).
 *
 * Import this module once from each window entry. It is the only place that
 * pulls in fonts, Tailwind, design tokens, shared component styles and the
 * base theme, so a new window cannot ship without styles.
 */
import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-500.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/rajdhani/latin-500.css";
import "@fontsource/rajdhani/latin-600.css";
import "@fontsource/orbitron/latin-500.css";
import "@fontsource/orbitron/latin-600.css";

import "../styles/index.css";
import "../styles/effects.css";
import "../styles/ui-controls.css";
import "./base.css";
