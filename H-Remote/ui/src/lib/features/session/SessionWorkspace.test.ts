import { fireEvent, render, waitFor } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import SessionWorkspace from "./SessionWorkspace.svelte";
import { resetMockState } from "../../ipc/mock";
import { app } from "../../state/app.svelte";
import { sessions } from "../../state/sessions.svelte";

let fullscreenElement: Element | null = null;

function server(id: string, name: string) {
  return {
    id,
    protocol: "rdp" as const,
    displayName: name,
    classVersion: 1,
    subTitle: "",
    iconBase64: null,
    colorHex: "",
    tags: [],
    treeNodes: [],
    note: "",
    commandBeforeConnected: "",
    hideCommandBeforeConnectedWindow: false,
    commandAfterDisconnected: "",
    selectedRunnerName: null,
    alwaysOpenInNewTabWindow: false,
    sessionId: null,
    sourceId: "local",
  };
}

function columnWeights(style: string | null): number[] {
  const match = /grid-template-columns:([^;]+)/.exec(style ?? "");
  return match
    ? match[1].trim().split(/\s+/).map((value) => Number.parseFloat(value))
    : [];
}

async function gridWorkspace() {
  await sessions.connect(server("mock-rdp-1", "Seam one"));
  await sessions.connect(server("mock-vnc-1", "Seam two"));
  await sessions.setGridMode(true);
  const { container } = render(SessionWorkspace);
  const panes = container.querySelector(".panes") as HTMLElement;
  panes.getBoundingClientRect = () =>
    ({
      x: 0,
      y: 0,
      top: 0,
      left: 0,
      right: 1000,
      bottom: 600,
      width: 1000,
      height: 600,
      toJSON: () => ({}),
    }) as DOMRect;
  return { container, panes };
}

beforeEach(() => {
  resetMockState();
  app.resetForTests();
  sessions.resetForTests();
  fullscreenElement = null;
  Object.defineProperty(document, "fullscreenElement", {
    configurable: true,
    get: () => fullscreenElement,
  });
  Object.defineProperty(document.documentElement, "requestFullscreen", {
    configurable: true,
    value: async () => {
      fullscreenElement = document.documentElement;
      document.dispatchEvent(new Event("fullscreenchange"));
    },
  });
  Object.defineProperty(document, "exitFullscreen", {
    configurable: true,
    value: async () => {
      fullscreenElement = null;
      document.dispatchEvent(new Event("fullscreenchange"));
    },
  });
});

afterEach(() => {
  delete (document as unknown as Record<string, unknown>).fullscreenElement;
});

describe("session workspace full screen", () => {
  it("fills the rim and reveals the controls from the top edge", async () => {
    const { container } = render(SessionWorkspace);
    const workspace = container.querySelector(".workspace");
    expect(workspace).not.toBeNull();

    await fireEvent.keyDown(document, { key: "F11" });
    await waitFor(() => expect(workspace).toHaveClass("fullscreen"));
    expect(workspace).not.toHaveClass("controls-visible");

    const header = container.querySelector(".workspace-bar") as HTMLElement;
    expect(header.inert).toBe(true);
    expect(header).toHaveAttribute("aria-hidden", "true");
    const topReveal = container.querySelector(".top-reveal");
    expect(topReveal).not.toBeNull();

    await fireEvent.pointerEnter(topReveal!);
    await waitFor(() => expect(workspace).toHaveClass("controls-visible"));
    expect(header.inert).toBe(false);

    await fireEvent.pointerLeave(header!);
    await waitFor(() => expect(workspace).not.toHaveClass("controls-visible"), {
      timeout: 2000,
    });

    await fireEvent.keyDown(document, { key: "F11" });
    await waitFor(() => expect(workspace).not.toHaveClass("fullscreen"));
  });
});

describe("session workspace grid seams", () => {
  it("fills the gutter with resizable, keyboard-accessible seams", async () => {
    const { container, panes } = await gridWorkspace();
    const seams = container.querySelectorAll(".seam.vertical");
    expect(seams).toHaveLength(1);

    const seam = seams[0] as HTMLElement;
    expect(seam).toHaveAttribute("role", "separator");
    expect(seam).toHaveAttribute("aria-orientation", "vertical");
    expect(seam).toHaveAttribute("tabindex", "0");
    expect(columnWeights(panes.getAttribute("style"))).toEqual([1, 1]);

    await fireEvent.pointerDown(seam, { pointerId: 3, clientX: 500, button: 0 });
    await fireEvent.pointerMove(seam, { pointerId: 3, clientX: 620 });
    await fireEvent.pointerUp(seam, { pointerId: 3, clientX: 620 });

    const dragged = columnWeights(panes.getAttribute("style"));
    expect(dragged).toHaveLength(2);
    expect(dragged[0]).toBeGreaterThan(dragged[1]);
    // 1000px host minus one 6px gutter, split between the two panes.
    expect(dragged[0] + dragged[1]).toBeCloseTo(994);

    await fireEvent.dblClick(seam);
    expect(columnWeights(panes.getAttribute("style"))).toEqual([1, 1]);
  });

  it("nudges the seam with the arrow keys and resets on double click", async () => {
    const { container, panes } = await gridWorkspace();
    const seam = container.querySelector(".seam.vertical") as HTMLElement;

    await fireEvent.keyDown(seam, { key: "ArrowLeft" });
    const nudged = columnWeights(panes.getAttribute("style"));
    expect(nudged[0]).toBeLessThan(nudged[1]);

    await fireEvent.keyDown(seam, { key: "Home" });
    expect(columnWeights(panes.getAttribute("style"))).toEqual(nudged);

    await fireEvent.dblClick(seam);
    expect(columnWeights(panes.getAttribute("style"))).toEqual([1, 1]);
  });

  it("renders one seam per internal grid line", async () => {
    const ids = ["mock-rdp-1", "mock-rdp-2", "mock-ssh-1", "mock-vnc-1"];
    for (const [index, id] of ids.entries()) {
      await sessions.connect(server(id, `Pane ${index + 1}`));
    }
    await sessions.setGridMode(true);
    await sessions.setLayout("4-grid");
    const { container } = render(SessionWorkspace);
    await waitFor(() =>
      expect(container.querySelectorAll(".cell")).toHaveLength(4),
    );
    expect(container.querySelectorAll(".seam.vertical")).toHaveLength(1);
    expect(container.querySelectorAll(".seam.horizontal")).toHaveLength(1);
  });
});

describe("session workspace header", () => {
  it("is a window drag region and ignores double-clicks on controls", async () => {
    const { container } = await gridWorkspace();
    const header = container.querySelector(".workspace-bar") as HTMLElement;
    expect(header).toHaveAttribute("data-tauri-drag-region");
    expect(container.querySelector(".tabs")).toHaveAttribute(
      "data-tauri-drag-region",
    );
    expect(container.querySelector(".workspace-actions")).toHaveAttribute(
      "data-tauri-drag-region",
    );

    // Standalone is false here, and the Tauri runtime is absent; the handler
    // must no-op instead of throwing or maximizing an embedded workspace.
    await fireEvent.dblClick(header);
  });
});
