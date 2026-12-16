// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { address, appPath, basePath } from "./base";
import { navigate } from "./router";

describe("at the root of a host", () => {
  it("leaves paths alone", () => {
    expect(basePath()).toBe("");
    expect(address("/d/1")).toBe("/d/1");
    expect(appPath("/d/1")).toBe("/d/1");
  });
});

describe("under a path prefix", () => {
  let meta: HTMLMetaElement;

  beforeEach(() => {
    meta = document.createElement("meta");
    meta.name = "split-brain-base";
    meta.content = "/split-brain";
    document.head.append(meta);
  });

  afterEach(() => {
    meta.remove();
    history.replaceState(null, "", "/");
  });

  it("adds it to addresses and takes it off again", () => {
    expect(address("/d/1")).toBe("/split-brain/d/1");
    expect(appPath("/split-brain/d/1")).toBe("/d/1");
    expect(appPath("/split-brain")).toBe("/");
    expect(appPath("/split-brainy/d/1")).toBe("/split-brainy/d/1");
  });

  it("navigates below it", () => {
    navigate("/d/1/trash?x=1");
    expect(location.pathname + location.search).toBe("/split-brain/d/1/trash?x=1");
  });
});
