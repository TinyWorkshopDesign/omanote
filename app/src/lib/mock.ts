// In-memory stand-in for the Rust backend, used only when the UI runs in a
// plain browser (`npm run dev`) instead of inside Tauri. Never loaded in the
// packaged app: api.ts imports it dynamically after checking for Tauri.

import type { Folder, Note, NoteSummary, Status, SyncReport, TrashItem } from "./api";

const folders: Folder[] = [
  { id: "r".repeat(32), parent_id: "", title: "Omanote", icon: "", note_count: 0 },
  { id: "a".repeat(32), parent_id: "r".repeat(32), title: "Groceries", icon: "🛒", note_count: 1 },
  { id: "b".repeat(32), parent_id: "r".repeat(32), title: "Work", icon: "💼", note_count: 1 },
  { id: "c".repeat(32), parent_id: "b".repeat(32), title: "Projects", icon: "", note_count: 1 },
];

const notes: (Note & { title: string })[] = [
  {
    id: "1".repeat(32),
    parent_id: "a".repeat(32),
    title: "Saturday shopping",
    text: "Saturday shopping\n- [ ] milk 1.20 €\n- [x] bread 2.50 €\n- [ ] coffee 4 €\ntotal\n\ndiscount = 10%\ntotal - discount =",
    updated_time: Date.now() - 600_000,
    created_time: Date.now() - 86_400_000,
    encrypted: false,
  },
  {
    id: "2".repeat(32),
    parent_id: "b".repeat(32),
    title: "Monday meeting",
    text: "Monday meeting\n# Agenda\n- quarterly budget: 12500 €\n- team: 7 people\n12500 / 7 =\n\n- [ ] prepare slides\n- [ ] send the invite",
    updated_time: Date.now() - 3_600_000,
    created_time: Date.now() - 172_800_000,
    encrypted: false,
  },
];

notes.push(
  {
    id: "3".repeat(32),
    parent_id: "c".repeat(32),
    title: "Omanote",
    text: "Omanote\n- [x] folder tree\n- [ ] bottom bar",
    updated_time: Date.now() - 7_200_000,
    created_time: Date.now() - 7_200_000,
    encrypted: false,
  },
  {
    id: "4".repeat(32),
    parent_id: "r".repeat(32),
    title: "Quick idea",
    text: "Quick idea\n2+2=",
    updated_time: Date.now() - 60_000,
    created_time: Date.now() - 60_000,
    encrypted: false,
  },
  {
    id: "5".repeat(32),
    parent_id: "b".repeat(32),
    title: "Tokyo trip",
    text: "Tokyo trip\nhotel = 240 $\nhotel in € =\n1 € = 1.05 $\n100 € in $ =\n120000 ¥ in € =",
    updated_time: Date.now() - 30_000,
    created_time: Date.now() - 30_000,
    encrypted: false,
  },
);

const images = new Map<string, string>();

// Trashed notes and folders keep their data so they can be restored.
const trashed: { item: TrashItem; note?: (typeof notes)[number]; folder?: Folder }[] = [];

const id32 = () => Array.from({ length: 32 }, () => "0123456789abcdef"[Math.floor(Math.random() * 16)]).join("");

// Older notes, so the list shows its date sections (yesterday, last week, months ago).
const DAY = 86_400_000;
for (const [days, folder, text] of [
  [1, "a", "Pantry\n- [x] flour\n- [ ] olive oil\n- [ ] coffee"],
  [3, "b", "Quarterly review\nrevenue = 48000 €\ncosts = 31500 €\nrevenue - costs ="],
  [5, "r", "Ideas for the weekend\n- hike to the lake\n- try the new bakery"],
  [12, "c", "Project timeline\n# Milestones\n- design done\n- beta in two weeks"],
  [24, "b", "Meeting notes\nAgree on the budget, then hire."],
  [70, "r", "Books to read\n- [ ] Dune\n- [ ] The Left Hand of Darkness"],
  [400, "a", "Old shopping list\nmilk, eggs"],
] as [number, string, string][]) {
  notes.push({
    id: id32(),
    parent_id: folder.repeat(32),
    title: text.split("\n")[0],
    text,
    updated_time: Date.now() - days * DAY - 3_600_000,
    created_time: Date.now() - days * DAY - 3_600_000,
    encrypted: false,
  });
}
const summary = (n: (typeof notes)[number]): NoteSummary => ({
  id: n.id,
  parent_id: n.parent_id,
  title: n.text.split("\n")[0],
  preview: n.text.split("\n").slice(1).join(" "),
  updated_time: n.updated_time,
  is_conflict: false,
  encrypted: false,
});
const subtree = (root: string): string[] => [root, ...folders.filter((f) => f.parent_id === root).flatMap((f) => subtree(f.id))];

const mockPlatform =
  (typeof location !== "undefined" && new URLSearchParams(location.search).get("platform")) || "macos";
const status: Status = {
  // `?setup` in the URL starts from the first-run setup screen.
  configured: !(typeof location !== "undefined" && new URLSearchParams(location.search).has("setup")),
  server_url: "http://localhost:22300",
  email: "demo@omanote",
  root_folder_id: "r".repeat(32),
  e2ee: true,
  locked: false,
  hotkey: "Alt+A",
  // `?platform=android` or `?platform=ios` shows the phone interface.
  mobile: mockPlatform !== "macos",
  platform: mockPlatform,
  omarchy: false,
  local: false,
  whole_joplin: false,
  data_dir: "~/Library/Application Support/app.omanote",
  tablet: false,
  // `?relogin` / `?e2eeoff` in the address show those sync problems in Settings → Account.
  login_refused: typeof location !== "undefined" && new URLSearchParams(location.search).has("relogin"),
  e2ee_off_pending: typeof location !== "undefined" && new URLSearchParams(location.search).has("e2eeoff"),
};

const empty: SyncReport = {
  uploaded: 0, downloaded: 0, deleted_local: 0, deleted_remote: 0,
  conflicts: 0, still_encrypted: 0, needs_password: false, errors: [],
};

function counts() {
  for (const f of folders) f.note_count = notes.filter((n) => n.parent_id === f.id).length;
}

export async function mockInvoke(
  cmd: string,
  args: Record<string, unknown> = {},
  options?: { headers?: unknown },
): Promise<unknown> {
  const a = args as Record<string, string | undefined>;
  counts();
  switch (cmd) {
    case "get_status":
      return { ...status }; // a fresh object, like the real backend
    case "fx_rates":
      // Stand-in for the ECB table the app caches once a day.
      return {
        base: "EUR",
        date: "2026-09-25",
        fetched_at: Math.floor(Date.now() / 1000),
        rates: { USD: 1.08, GBP: 0.85, CHF: 0.94, JPY: 170.2 },
        error: null,
      };
    case "list_folders":
      return folders;
    case "set_notes_home":
      status.root_folder_id = a.folderId ?? status.root_folder_id;
      return null;
    case "setup":
      status.login_refused = false;
      return null;
    case "accept_e2ee_off":
      status.e2ee_off_pending = false;
      status.e2ee = false;
      return { ...empty };
    case "set_root_folder":
      status.root_folder_id = a.folderId || status.root_folder_id;
      status.whole_joplin = false;
      status.configured = true;
      return a.folderId ?? status.root_folder_id;
    case "set_whole_joplin":
      status.whole_joplin = Boolean((args as { enabled?: boolean }).enabled);
      return null;
    case "list_notes": {
      const ids = a.folderId ? [a.folderId] : subtree(status.whole_joplin ? "" : status.root_folder_id);
      return notes.filter((n) => ids.includes(n.parent_id)).map(summary).sort((x, y) => y.updated_time - x.updated_time);
    }
    case "search_notes":
      return notes.filter((n) => n.text.toLowerCase().includes((a.query ?? "").toLowerCase())).map(summary);
    case "get_note":
      return notes.find((n) => n.id === a.id) ?? trashed.find((x) => x.item.id === a.id)?.note ?? null;
    case "create_note": {
      const n = {
        id: id32(),
        parent_id: a.folderId || status.root_folder_id,
        title: (a.text ?? "").split("\n")[0],
        text: a.text ?? "",
        updated_time: Date.now(),
        created_time: Date.now(),
        encrypted: false,
      };
      notes.unshift(n);
      return n;
    }
    case "update_note": {
      const n = notes.find((x) => x.id === a.id)!;
      n.text = a.text ?? "";
      n.updated_time = Date.now();
      return n;
    }
    case "move_note": {
      const n = notes.find((x) => x.id === a.id)!;
      n.parent_id = a.folderId!;
      return null;
    }
    case "trash_note": {
      const [n] = notes.splice(notes.findIndex((x) => x.id === a.id), 1);
      const title = n.text.split("\n")[0];
      trashed.push({ item: { id: n.id, parent_id: n.parent_id, title, is_folder: false, deleted_time: Date.now(), encrypted: false }, note: n });
      return null;
    }
    case "check_update":
      // `?update` in the address shows the "update available" state.
      return location.search.includes("update") ? { version: "9.9.9", notes: "", can_install: true } : null;
    case "install_update":
      return null;
    case "cli_path":
      return "/Applications/Omanote.app/Contents/MacOS/omanote";
    case "list_trash":
      return trashed.map((x) => x.item);
    case "restore_item": {
      const i = trashed.findIndex((x) => x.item.id === a.id);
      const [x] = trashed.splice(i, 1);
      if (x.note) {
        if (!folders.some((f) => f.id === x.note!.parent_id)) x.note.parent_id = status.root_folder_id;
        notes.push(x.note);
      }
      if (x.folder) {
        if (!folders.some((f) => f.id === x.folder!.parent_id)) x.folder.parent_id = "";
        folders.push(x.folder);
        for (const c of trashed.filter((y) => y.item.parent_id === x.folder!.id)) {
          trashed.splice(trashed.indexOf(c), 1);
          if (c.note) notes.push(c.note);
        }
      }
      return null;
    }
    case "purge_item": {
      for (const x of trashed.filter((y) => y.item.id === a.id || y.item.parent_id === a.id)) trashed.splice(trashed.indexOf(x), 1);
      return null;
    }
    case "empty_trash": {
      const n = trashed.length;
      trashed.length = 0;
      return n;
    }
    case "reupload_local":
      return { ...empty, uploaded: notes.length + folders.length };
    case "create_folder": {
      const f = { id: id32(), parent_id: a.parentId ?? status.root_folder_id, title: a.title ?? "", icon: "", note_count: 0 };
      folders.push(f);
      return f;
    }
    case "move_folder": {
      folders.find((f) => f.id === a.id)!.parent_id = a.parentId!;
      return null;
    }
    case "trash_folder": {
      const [f] = folders.splice(folders.findIndex((x) => x.id === a.id), 1);
      const now = Date.now();
      trashed.push({ item: { id: f.id, parent_id: f.parent_id, title: f.title, is_folder: true, deleted_time: now, encrypted: false }, folder: f });
      for (const n of notes.filter((x) => x.parent_id === f.id)) {
        notes.splice(notes.indexOf(n), 1);
        trashed.push({ item: { id: n.id, parent_id: f.id, title: n.text.split("\n")[0], is_folder: false, deleted_time: now, encrypted: false }, note: n });
      }
      return null;
    }
    case "rename_folder": {
      folders.find((f) => f.id === a.id)!.title = a.title ?? "";
      return null;
    }
    case "sync_now":
      return empty;
    case "promote_note": {
      const n = notes.find((x) => x.id === a.id);
      if (n) n.updated_time = Date.now();
      return null;
    }
    case "timer_command":
      return /^\s*timer\b/i.test(a.line ?? "");
    case "ocr_image":
    case "ocr_file":
      return "Recognized text (demo)";
    case "toggle_pin":
      return true;
    case "add_image": {
      const id = id32();
      images.set(id, URL.createObjectURL(new Blob([args as unknown as Uint8Array<ArrayBuffer>], { type: "image/png" })));
      return id;
    }
    case "add_image_file":
      return id32();
    case "update_image": {
      const id = (options?.headers as Record<string, string> | undefined)?.["x-id"] ?? "";
      images.set(id, URL.createObjectURL(new Blob([args as unknown as Uint8Array<ArrayBuffer>], { type: "image/png" })));
      return null;
    }
    case "resource_path":
      return images.get(a.id ?? "") ?? null;
    case "resource_bytes": {
      const url = images.get(a.id ?? "");
      if (!url) throw "RESOURCE_MISSING";
      return (await fetch(url)).arrayBuffer();
    }
    default:
      return null;
  }
}
