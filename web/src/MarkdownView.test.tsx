// @vitest-environment jsdom
import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ImagesContext } from "./context";
import type { ImageLoader } from "./images";
import { MarkdownView } from "./MarkdownView";

afterEach(cleanup);

function loader(known: Record<string, string>): ImageLoader {
  return {
    load: vi.fn(async (path: string) => known[path] ?? null),
    forget: vi.fn(),
    dispose: vi.fn(),
  };
}

function show(source: string, images: ImageLoader) {
  return render(
    <ImagesContext.Provider value={images}>
      <MarkdownView source={source} from="notes/house.md" />
    </ImagesContext.Provider>,
  );
}

describe("MarkdownView images", () => {
  it("shows an image of the domain from the address the loader gives", async () => {
    const images = loader({ "photos/plan.png": "blob:plan" });
    const { container } = show("![The plan](../photos/plan.png)", images);
    await waitFor(() => expect(container.querySelector("img")?.getAttribute("src")).toBe("blob:plan"));
    expect(images.load).toHaveBeenCalledWith("photos/plan.png");
    expect(container.querySelector("img")?.alt).toBe("The plan");
  });

  it("says so when the image is not there, and never loads an outside one", async () => {
    const images = loader({});
    const { container } = show("![Gone](../photos/gone.png) ![Out](https://evil.example/p.png)", images);
    await waitFor(() => expect(container.textContent).toContain("🖼 Gone (not found)"));
    expect(container.querySelector("img")).toBeNull();
    expect(container.textContent).toContain("🖼 Out (external, not loaded)");
    expect(images.load).toHaveBeenCalledTimes(1);
  });
});
