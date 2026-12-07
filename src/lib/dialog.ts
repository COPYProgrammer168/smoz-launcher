import { open } from "@tauri-apps/plugin-dialog";

export async function pickExe(): Promise<string | null> {
  const result = await open({
    multiple: false,
    title: "Choose a game executable",
    filters: [{ name: "Executable", extensions: ["exe"] }],
  });
  return typeof result === "string" ? result : null;
}

export async function pickImage(): Promise<string | null> {
  const result = await open({
    multiple: false,
    title: "Choose a cover image",
    filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp"] }],
  });
  return typeof result === "string" ? result : null;
}

export async function pickFolder(): Promise<string | null> {
  const result = await open({
    directory: true,
    multiple: false,
    title: "Choose a folder to scan",
  });
  return typeof result === "string" ? result : null;
}
