// Interface icons, drawn the way Omarchy draws the bar, the menu and the panels:
// monochrome glyphs from a Nerd Font (see Omarchy's manual/38-fonts.md and
// shell/Ui/OpticalGlyph.qml — its menu names glyphs such as U+F035C for "menu").
//
// The glyphs come from Nerd Fonts' Symbols Nerd Font (MIT) and live in
// app/static/fonts/omanote-symbols.woff2 as a subset: `tools/gen-symbol-font.py`
// cuts it from the pinned upstream release and writes symbols.generated.ts with
// the name -> codepoint map. Add an icon by naming its glyph there and rerunning
// that script.
//
// They use currentColor, so they follow the theme. Used both in Svelte ({@html})
// and in CodeMirror widgets.

import { CODEPOINTS, type IconName } from "./symbols.generated";
import FOLDER_GLYPHS from "./folderGlyphs.json";

/**
 * One icon as HTML. The text is a private-use glyph drawn by the bundled font
 * (the `.ico` rule in app.css sizes and centres it); `aria-hidden` because every
 * caller labels the control itself.
 */
function glyph(name: IconName): string {
  return `<span class="ico" aria-hidden="true">${String.fromCodePoint(CODEPOINTS[name])}</span>`;
}

/**
 * Sets `--ico-s` / `--ico-l` (small and large icon sizes, in CSS px). Glyphs are
 * text: whole device pixels keep them crisp at any display scale (1.25 on many
 * Linux laptops, 2 on Retina).
 *
 * The large size is the command icons' (toolbars, headers). With a mouse or a
 * trackpad they are smaller than under a finger, which needs the bigger target;
 * the matching button size is `--hit` in app.css.
 */
export function fitIconsToScreen() {
  const coarse = matchMedia("(pointer: coarse)");
  let off: (() => void) | undefined;
  const apply = () => {
    off?.();
    const dpr = window.devicePixelRatio || 1;
    const size = (target: number) => Math.round(target * dpr) / dpr;
    const root = document.documentElement.style;
    root.setProperty("--ico-s", `${size(15)}px`);
    root.setProperty("--ico-l", `${size(coarse.matches ? 22 : 18)}px`);
    const scale = matchMedia(`(resolution: ${dpr}dppx)`);
    scale.addEventListener("change", apply, { once: true });
    off = () => scale.removeEventListener("change", apply);
  };
  coarse.addEventListener("change", apply);
  apply();
}

export const icons = {
  /** Folder tree panel. */
  menu: glyph("menu"),
  /** New note. */
  plus: glyph("plus"),
  /** Close a panel or remove something. */
  close: glyph("close"),
  /** Settings panel. */
  settings: glyph("settings"),
  /** Search notes. */
  search: glyph("search"),
  /** Keep the window on top. */
  pin: glyph("pin"),
  /** OCR of a screen region. */
  capture: glyph("capture"),
  /** Sync: two arrows chasing each other, coloured by state. */
  sync: glyph("sync"),
  /** Folder options. */
  more: glyph("more"),
  /** Back (stack navigation), previous. */
  prev: glyph("prev"),
  /** Forward, disclosure. */
  next: glyph("next"),
  /** Collapsed tree branch. */
  expand: glyph("expand"),
  /** Open tree branch. */
  collapse: glyph("collapse"),
  /** Conflicting copy of a note. */
  warn: glyph("warn"),
  /** Picture: a framed landscape. */
  image: glyph("image"),
  /** Text from an image. */
  ocr: glyph("ocr"),
  /** Encrypted note. */
  lock: glyph("lock"),
  /** New folder. */
  folderAdd: glyph("folderAdd"),
  /** A note in the tree. */
  note: glyph("note"),
  /** Joplin's trash. */
  trash: glyph("trash"),
  /** Take back out of the trash: an arrow turning back. */
  restore: glyph("restore"),
  /** Handwriting and sketches (pen tool). */
  draw: glyph("draw"),
  /** Sketch eraser (rubs out pixels). */
  eraser: glyph("eraser"),
  /** Sketch eraser that removes whole strokes. */
  eraserStroke: glyph("eraserStroke"),
  /** Sketch ink: ballpoint pen. */
  pen: glyph("pen"),
  /** Sketch ink: pencil. */
  pencil: glyph("pencil"),
  /** Sketch ink: highlighter. */
  marker: glyph("marker"),
  /** Sketch ink: fountain pen (follows the nib angle and barrel roll). */
  fountainPen: glyph("fountainPen"),
  /** Sketch lasso: select, move and resize strokes (iPad). */
  lasso: glyph("lasso"),
  /** Sketch ruler for straight lines (iPad). */
  ruler: glyph("ruler"),
  /** Undo a stroke. */
  undo: glyph("undo"),
  /** Redo a stroke. */
  redo: glyph("redo"),
  /** Confirm. */
  check: glyph("check"),
  /** Take a photo. */
  camera: glyph("camera"),
  /** New note (compose). */
  compose: glyph("compose"),
  /** Show or hide the folders sidebar. */
  sidebar: glyph("sidebar"),
  /** A folder in the sidebar. */
  folder: glyph("folder"),
  /** "All Notes" in the sidebar. */
  allNotes: glyph("allNotes"),
  /** Sorting menu of the note list. */
  sort: glyph("sort"),
  /** Focus mode: only the note. */
  focus: glyph("focus"),
  /** Leave focus mode. */
  unfocus: glyph("unfocus"),
  /** Move a note to another folder. */
  move: glyph("move"),
  /** Duplicate a note. */
  duplicate: glyph("duplicate"),
  /** Settings categories. */
  general: glyph("general"),
  appearance: glyph("appearance"),
  account: glyph("account"),
  notebook: glyph("notebook"),
  keyboard: glyph("keyboard"),
  robot: glyph("robot"),
  wrench: glyph("wrench"),
  info: glyph("info"),
  /** Sync status in the sidebar footer. */
  cloudOk: glyph("cloudOk"),
  cloudOff: glyph("cloudOff"),
};

/**
 * A folder's icon: Joplin stores an emoji, Omanote draws the matching glyph of
 * the icon font (`folderGlyphs.json`) so folders look like the rest of the UI.
 * Joplin's data is untouched. Unknown emoji and folders without one get the
 * plain folder glyph.
 */
export function folderIcon(emoji: string): string {
  // Variation selectors (U+FE0F) and skin tones do not change the meaning.
  const key = emoji.replace(/[\uFE0E\uFE0F]|\uD83C[\uDFFB-\uDFFF]/g, "").trim();
  const name = (FOLDER_GLYPHS as Record<string, string>)[key];
  return name && name in CODEPOINTS ? glyph(name as IconName) : icons.folder;
}

