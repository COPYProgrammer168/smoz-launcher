import { open, save } from "@tauri-apps/plugin-dialog";

export async function pickExe(): Promise<string | null> {
  const result = await open({
    multiple: false,
    title: "Choose a game executable",
    filters: [{ name: "Executable", extensions: ["exe"] }],
  });
  return typeof result === "string" ? result : null;
}

export async function pickApplication(): Promise<string | null> {
  const result = await open({
    multiple: false,
    title: "Choose an application",
    filters: [{ name: "Applications", extensions: ["exe"] }],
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

export async function pickCoverMedia(): Promise<string | null> {
  const result = await open({
    multiple: false,
    title: "Choose a cover image or video",
    filters: [
      {
        name: "Cover media",
        extensions: ["png", "jpg", "jpeg", "webp", "mp4", "webm", "m4v"],
      },
      { name: "Images", extensions: ["png", "jpg", "jpeg", "webp"] },
      { name: "Videos", extensions: ["mp4", "webm", "m4v"] },
    ],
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

export async function pickBackupSave(): Promise<string | null> {
  const stamp = new Date().toISOString().slice(0, 10);
  const result = await save({
    title: "Save SMOZ Launcher backup",
    defaultPath: `smoz-backup-${stamp}.json`,
    filters: [{ name: "SMOZ Backup", extensions: ["json"] }],
  });
  return typeof result === "string" ? result : null;
}

export async function pickBackupFile(): Promise<string | null> {
  const result = await open({
    multiple: false,
    title: "Choose a SMOZ Launcher backup",
    filters: [{ name: "SMOZ Backup", extensions: ["json"] }],
  });
  return typeof result === "string" ? result : null;
}
