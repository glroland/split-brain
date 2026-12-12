import { type Api, ApiError } from "./api";
import { relativeLink, resolveTarget } from "./links";
import { join, maxFile, stem } from "./names";
import type { Summary } from "./types";

/** Shows images from a domain: fetched with the person's token, shown from a temporary address. */
export interface ImageLoader {
  /** The address to show the image at `path` from, or null when there is no such image. */
  load(path: string): Promise<string | null>;
  /** Forgets what it knew of a path, after an image was added there. */
  forget(path: string): void;
  dispose(): void;
}

export function createImageLoader(api: Api, domain: string): ImageLoader {
  const known = new Map<string, Promise<string | null>>();

  async function fetchImage(path: string): Promise<string | null> {
    try {
      const found = await api.get<{ items: Summary[] }>(`/domains/${domain}/documents`, { query: { prefix: path, limit: 5 } });
      const doc = found.items.find((item) => item.path === path && item.type === "image");
      if (!doc) return null;
      const blob = await api.blob(`/domains/${domain}/documents/${doc.id}/content`);
      return blob.type.startsWith("image/") ? URL.createObjectURL(blob) : null;
    } catch {
      return null;
    }
  }

  return {
    load(path) {
      let pending = known.get(path);
      if (!pending) {
        pending = fetchImage(path);
        known.set(path, pending);
      }
      return pending;
    },
    forget(path) {
      const old = known.get(path);
      known.delete(path);
      void old?.then((url) => url && URL.revokeObjectURL(url));
    },
    dispose() {
      for (const pending of known.values()) void pending.then((url) => url && URL.revokeObjectURL(url));
      known.clear();
    },
  };
}

/** A loader for the editor: the address of the image a markdown target names, seen from the page at `from`. */
export function loaderFor(images: ImageLoader, from: string): (target: string) => Promise<string | null> {
  return (target) => {
    const found = resolveTarget(from, target);
    return found ? images.load(found.path) : Promise.resolve(null);
  };
}

export const isImageFile = (file: File) => file.type.startsWith("image/");

const pad = (n: number) => String(n).padStart(2, "0");

/** The name a pasted or dropped image gets: its own, or a time when the browser gave it none (a screenshot is `image.png`). */
export function imageName(file: File, now = new Date()): string {
  const generic = file.name === "" || /^image\.[a-z0-9]+$/i.test(file.name);
  if (!generic) return file.name;
  const extension = file.type.split("/")[1]?.split("+")[0] || "png";
  const stamp = `${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}-${pad(now.getHours())}${pad(now.getMinutes())}${pad(now.getSeconds())}`;
  return `pasted-${stamp}.${extension === "jpeg" ? "jpg" : extension}`;
}

const escapeAlt = (text: string) => text.replace(/[[\]\\]/g, "\\$&");

export interface ImagesAdded {
  /** Markdown for the images that went in, one per paragraph. */
  markdown: string;
  failed: { name: string; reason: string }[];
}

/**
 * Adds images to the folder of the page they go in, as documents, and gives
 * the markdown that shows them. A name already taken is not overwritten: the
 * image gets `-2`, `-3` and so on. The link is relative to the page, so it
 * works in any markdown viewer and is rewritten if either is moved.
 */
export async function addImages(
  api: Api,
  domain: string,
  page: string,
  files: File[],
  images?: ImageLoader,
): Promise<ImagesAdded> {
  const folder = page.split("/").slice(0, -1).join("/");
  const lines: string[] = [];
  const failed: ImagesAdded["failed"] = [];
  for (const file of files) {
    const name = imageName(file);
    try {
      if (file.size > maxFile) throw new Error("it is larger than 25 MB");
      const base = stem(name);
      const extension = name.slice(base.length);
      let path = "";
      for (let n = 1; ; n++) {
        path = join(folder, n === 1 ? name : `${base}-${n}${extension}`);
        try {
          await api.request("POST", `/domains/${domain}/files`, { query: { path, title: stem(path) }, raw: file });
          break;
        } catch (failure) {
          const taken = failure instanceof ApiError && failure.status === 409 && !failure.isSecretWarning;
          if (!taken || n >= 20) throw failure;
        }
      }
      images?.forget(path);
      lines.push(`![${escapeAlt(base.replace(/[-_]+/g, " "))}](${relativeLink(page, path)})`);
    } catch (failure) {
      failed.push({ name: file.name || name, reason: failure instanceof Error ? failure.message : String(failure) });
    }
  }
  return { markdown: lines.join("\n\n"), failed };
}
