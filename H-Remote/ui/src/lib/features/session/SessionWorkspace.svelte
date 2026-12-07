<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import type { MenuItem } from "../../components/ContextMenu.svelte";
  import ContextMenu from "../../components/ContextMenu.svelte";
  import ServerIcon from "../../components/ServerIcon.svelte";
  import Button from "../../components/Button.svelte";
  import Icon from "../../components/Icon.svelte";
  import { commands } from "../../ipc/client";
  import { isTauriRuntime } from "../../ipc/runtime";
  import { minimizeCurrentWindow } from "../../ipc/window";
  import { i18n } from "../../i18n/index.svelte";
  import { app } from "../../state/app.svelte";
  import { catalog } from "../../state/catalog.svelte";
  import { dialogs } from "../../state/dialogs.svelte";
  import { sessions } from "../../state/sessions.svelte";
  import SessionPane from "./SessionPane.svelte";
  import {
    availableLayouts,
    defaultTracks,
    isLayoutValid,
    MIN_TRACK_PX,
    resolveLayout,
    resizeTracks,
    SEAM_GAP,
    seamFraction,
  } from "./layouts";
  import type { TrackSizes } from "./layouts";

  interface Props {
    /** True when this component owns a dedicated session window. */
    standalone?: boolean;
  }
  let { standalone = false }: Props = $props();

  let menu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);
  let layoutOpen = $state(false);
  let fullscreen = $state(false);
  let controlsRevealed = $state(false);
  let dragId = $state<string | null>(null);
  let resizingWindow: ReturnType<typeof setTimeout> | undefined;
  let hideControlsTimer: ReturnType<typeof setTimeout> | undefined;
  let onKeydown: ((event: KeyboardEvent) => void) | undefined;
  let onFullscreen: (() => void) | undefined;
  let maximized = $state(false);
  let windowControlsReady = $state(false);
  let windowResizeUnlisten: (() => void) | undefined;
  let windowFocusUnlisten: (() => void) | undefined;
  let windowDisposed = false;
  let panes = $state<HTMLDivElement | null>(null);
  let trackSizes = $state<Record<string, TrackSizes>>({});
  let seamDrag = $state<SeamDrag | null>(null);

  type Axis = "columns" | "rows";
  interface SeamDrag {
    axis: Axis;
    index: number;
    pointerId: number;
    start: number;
    startTracks: number[];
    availablePx: number;
    element: HTMLElement;
  }

  const sessionsInWorkspace = $derived(sessions.sessions);
  const active = $derived(
    sessionsInWorkspace.find((session) => session.id === sessions.activeId) ??
      sessionsInWorkspace[0] ??
      null,
  );
  const focused = $derived(
    sessions.focusedId
      ? (sessionsInWorkspace.find((session) => session.id === sessions.focusedId) ?? null)
      : null,
  );
  const gridActive = $derived(
    !focused && sessions.gridMode && sessionsInWorkspace.length >= 2,
  );
  const activeVnc = $derived(active?.backend === "vnc");
  const activeRdp = $derived(active?.backend === "ironRdp");
  const layoutOptions = $derived(availableLayouts(sessionsInWorkspace.length));
  const layout = $derived(
    resolveLayout(sessions.layout, sessionsInWorkspace.length),
  );
  const trackKey = $derived(
    `${layout.id}:${layout.columns}x${layout.rows}:${sessionsInWorkspace.length}`,
  );
  const tracks = $derived(trackSizes[trackKey] ?? defaultTracks(layout));
  const gridStyle = $derived.by(() => {
    if (!gridActive) {
      return "display:grid;grid-template-columns:1fr;grid-template-rows:1fr;height:100%;";
    }
    const columns = tracks.columns
      .map((weight) => `${weight.toFixed(4)}fr`)
      .join(" ");
    const rows = tracks.rows.map((weight) => `${weight.toFixed(4)}fr`).join(" ");
    return `display:grid;grid-template-columns:${columns};grid-template-rows:${rows};gap:${fullscreen ? 0 : SEAM_GAP}px;height:100%;`;
  });
  const columnSeams = $derived(
    layout.columns > 1
      ? Array.from({ length: layout.columns - 1 }, (_, index) => ({
          index,
          fraction: seamFraction(tracks.columns, index),
        }))
      : [],
  );
  const rowSeams = $derived(
    layout.rows > 1
      ? Array.from({ length: layout.rows - 1 }, (_, index) => ({
          index,
          fraction: seamFraction(tracks.rows, index),
        }))
      : [],
  );

  // Tell the native keyboard hook which tab owns the remote keyboard so that
  // Alt+Tab can be forwarded to it instead of switching local applications.
  $effect(() => {
    if (!standalone || !isTauriRuntime) {
      return;
    }
    void commands.setActiveSession(sessions.activeId).catch(() => undefined);
  });

  onMount(() => {
    sessions.startEvents();
    if (!catalog.snapshot) {
      void catalog.load();
    }
    onKeydown = (event: KeyboardEvent) => {
      if (event.key === "F11") {
        event.preventDefault();
        void toggleFullscreen();
        return;
      }
      if (!event.ctrlKey || event.altKey || event.metaKey) {
        return;
      }
      if (event.key === "Tab") {
        event.preventDefault();
        sessions.cycle(event.shiftKey ? -1 : 1);
        return;
      }
      if (/^[1-9]$/.test(event.key)) {
        event.preventDefault();
        sessions.selectIndex(Number(event.key) - 1);
      }
    };
    onFullscreen = () => {
      if (!isTauriRuntime) {
        fullscreen = Boolean(document.fullscreenElement);
        if (!fullscreen) {
          controlsRevealed = false;
        }
      }
    };
    window.addEventListener("keydown", onKeydown);
    document.addEventListener("fullscreenchange", onFullscreen);
    if (isTauriRuntime) {
      void import("@tauri-apps/api/window").then(async ({ getCurrentWindow }) => {
        if (windowDisposed) {
          return;
        }
        const window = getCurrentWindow();
        if (standalone) {
          windowControlsReady = true;
        }
        try {
          maximized = await window.isMaximized();
          fullscreen = await window.isFullscreen();
          windowResizeUnlisten = await window.onResized(async () => {
            maximized = await window.isMaximized();
            fullscreen = await window.isFullscreen();
          });
          if (standalone) {
            // Re-sync whenever the shared window regains focus: the backend is
            // authoritative, and a `session:focus` event emitted while the
            // window was hidden/loading must not leave the workspace blank.
            windowFocusUnlisten = await window.onFocusChanged(({ payload }) => {
              if (payload) {
                void sessions.load();
              }
            });
          }
          if (windowDisposed) {
            windowResizeUnlisten?.();
            windowResizeUnlisten = undefined;
            windowFocusUnlisten?.();
            windowFocusUnlisten = undefined;
          }
        } catch (reason) {
          console.debug("session window state unavailable", reason);
        }
      });
    }
  });

  onDestroy(() => {
    windowDisposed = true;
    seamDrag = null;
    if (standalone && isTauriRuntime) {
      void commands.setActiveSession(null).catch(() => undefined);
    }
    if (onKeydown) {
      window.removeEventListener("keydown", onKeydown);
    }
    if (onFullscreen) {
      document.removeEventListener("fullscreenchange", onFullscreen);
    }
    windowResizeUnlisten?.();
    windowResizeUnlisten = undefined;
    if (resizingWindow) {
      clearTimeout(resizingWindow);
    }
    if (hideControlsTimer) {
      clearTimeout(hideControlsTimer);
    }
  });

  async function toggleMaximizeWindow(): Promise<void> {
    if (!isTauriRuntime) {
      return;
    }
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const window = getCurrentWindow();
    await window.toggleMaximize();
    maximized = await window.isMaximized();
  }

  /**
   * Double-click anywhere on the header that is not an interactive control
   * toggles maximize/restore, like a native title bar.
   */
  function onHeaderDoubleClick(event: MouseEvent): void {
    if (!standalone) {
      return;
    }
    const target = event.target as HTMLElement | null;
    if (
      target?.closest(
        "button, input, select, textarea, .tab, .window-control, [role='menuitem']",
      )
    ) {
      return;
    }
    void toggleMaximizeWindow();
  }

  async function closeWindow(): Promise<void> {
    if (!isTauriRuntime) {
      return;
    }
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    await getCurrentWindow().close();
  }

  const serverFor = (serverId: string) =>
    catalog.snapshot?.servers.find((server) => server.id === serverId);

  function revealControls(): void {
    if (hideControlsTimer) {
      clearTimeout(hideControlsTimer);
      hideControlsTimer = undefined;
    }
    controlsRevealed = true;
  }

  function scheduleHideControls(): void {
    if (!fullscreen) {
      return;
    }
    if (hideControlsTimer) {
      clearTimeout(hideControlsTimer);
    }
    hideControlsTimer = setTimeout(() => {
      hideControlsTimer = undefined;
      controlsRevealed = false;
    }, 400);
  }

  function onWorkspacePointerMove(event: PointerEvent): void {
    if (!fullscreen) {
      return;
    }
    const target = event.target as HTMLElement | null;
    if (event.clientY <= 10 || target?.closest(".workspace-bar")) {
      revealControls();
    } else {
      scheduleHideControls();
    }
  }

  async function toggleFullscreen(): Promise<void> {
    try {
      if (isTauriRuntime) {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        const window = getCurrentWindow();
        const next = !(await window.isFullscreen());
        await window.setFullscreen(next);
        fullscreen = next;
      } else if (document.fullscreenElement) {
        await document.exitFullscreen();
      } else {
        await document.documentElement.requestFullscreen();
      }
      controlsRevealed = false;
    } catch (reason) {
      await app.reportError(reason);
    }
  }

  async function copy(value: string, label: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(value);
      app.showNotice(`${label} copied`, "info");
    } catch (reason) {
      await app.reportError(reason);
    }
  }

  function menuFor(session: (typeof sessions.sessions)[number], event: MouseEvent): void {
    const server = serverFor(session.serverId);
    event.preventDefault();
    event.stopPropagation();
    const items: MenuItem[] = [
      { label: "Focus", action: () => sessions.focus(session.id) },
      {
        label: "Reconnect",
        action: () => void sessions.reconnect(session.id),
      },
      ...(session.backend === "ironRdp"
        ? [{ label: "Display…", action: () => sessions.openDisplay(session.id) }]
        : []),
      ...(server?.alternateCredentials ?? []).map((alternate) => ({
        label: `Connect via ${alternate.name || alternate.address || "alternate"}`,
        action: () => void sessions.connectVia(server!, alternate.name),
      })),
      {
        label: "Close tab",
        action: () => void sessions.close(session.id),
      },
      {
        label: "Close other tabs",
        action: () => void closeOthers(session.id),
      },
      { separator: true },
      ...(server
        ? [
            {
              label: i18n.t("common.edit"),
              action: () => catalog.openEdit(server),
            },
            {
              label: "Duplicate",
              action: () => void catalog.openDuplicate(server),
            },
            { separator: true },
          ]
        : []),
      {
        label: "Copy hostname",
        disabled: !server?.address,
        action: () => void copy(server?.address ?? "", "Hostname"),
      },
      {
        label: "Copy username",
        disabled: !server?.username,
        action: () => void copy(server?.username ?? "", "Username"),
      },
      {
        label: "Copy password",
        disabled: !server?.password,
        action: async () => {
          if (
            server?.password &&
            (await app.ensureVerified("Copy a stored password"))
          ) {
            await copy(server.password, "Password");
          }
        },
      },
      { separator: true },
      {
        label: "Create shortcut",
        action: () => void createShortcut(session),
      },
      {
        label: "Export .rdp",
        disabled: server?.protocol !== "rdp",
        action: () => void exportRdp(session),
      },
      { separator: true },
      { label: "Ctrl+Alt+Del", action: () => void sessions.sendCtrlAltDel(session.id) },
      ...resolutionItems(session),
      { separator: true },
      {
        label: "Customise tab buttons",
        action: () => void customiseButtons(),
      },
      { separator: true },
      {
        label: i18n.t("common.close") + " all tabs",
        danger: true,
        action: () => void closeAll(),
      },
    ];
    menu = { x: event.clientX, y: event.clientY, items };
  }

  function resolutionItems(session: (typeof sessions.sessions)[number]): MenuItem[] {
    const presets: Array<[string, number, number]> = [
      ["1024 × 768", 1024, 768],
      ["1280 × 720", 1280, 720],
      ["1920 × 1080", 1920, 1080],
    ];
    return [
      ...presets.map(([label, width, height]) => ({
        label: `Display: ${label}`,
        action: () => void sessions.resize(session.id, width, height),
      })),
      {
        label: "Display: fit pane",
        action: () => {
          const pane = document.querySelector<HTMLElement>(
            `[aria-label="${CSS.escape(session.serverName)} session"] .stage`,
          );
          if (pane) {
            const rect = pane.getBoundingClientRect();
            void sessions.resize(session.id, rect.width, rect.height);
          }
        },
      },
    ];
  }

  async function createShortcut(session: (typeof sessions.sessions)[number]): Promise<void> {
    try {
      const result = await commands.createShortcutForServers(
        [session.id],
        session.serverName,
        false,
      );
      app.showNotice(result.path, "info");
    } catch (reason) {
      await app.reportError(reason);
    }
  }

  async function exportRdp(session: (typeof sessions.sessions)[number]): Promise<void> {
    if (!(await app.ensureVerified("Export an .rdp file"))) {
      return;
    }
    try {
      const result = await commands.exportRdpServer(session.serverId);
      const blob = new Blob([result.content], { type: "application/x-rdp" });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = `${session.serverName.replace(/[\\/:*?"<>|]/g, "_")}.rdp`;
      anchor.click();
      URL.revokeObjectURL(url);
      if (result.warning) {
        app.showNotice(result.warning, "warning");
      }
    } catch (reason) {
      await app.reportError(reason);
    }
  }

  async function customiseButtons(): Promise<void> {
    const choice = await dialogs.message({
      title: "Tab buttons",
      message: "Toggle tab header buttons. Changes persist for every window.",
      buttons: [
        { value: "icons", label: `Icons: ${sessions.showIcons ? "on" : "off"}` },
        { value: "close", label: `Close: ${sessions.showClose ? "on" : "off"}` },
        {
          value: "reconnect",
          label: `Reconnect: ${sessions.showReconnect ? "on" : "off"}`,
        },
        { value: "cancel", label: i18n.t("common.close") },
      ],
    });
    if (choice === "icons") {
      await sessions.setTabButtons({ showIcons: !sessions.showIcons });
    } else if (choice === "close") {
      await sessions.setTabButtons({ showClose: !sessions.showClose });
    } else if (choice === "reconnect") {
      await sessions.setTabButtons({ showReconnect: !sessions.showReconnect });
    }
  }

  async function closeAll(): Promise<void> {
    const confirmed = await dialogs.confirm({
      title: "Close all session tabs?",
      message: `${sessionsInWorkspace.length} session(s) will be disconnected.`,
      danger: true,
    });
    if (!confirmed) {
      return;
    }
    for (const session of [...sessionsInWorkspace]) {
      await sessions.close(session.id);
    }
    if (standalone) {
      await closeDetachedWindow();
    }
  }

  async function closeOthers(keep: string): Promise<void> {
    for (const session of [...sessionsInWorkspace]) {
      if (session.id !== keep) {
        await sessions.close(session.id);
      }
    }
  }

  async function closeDetachedWindow(): Promise<void> {
    if (!isTauriRuntime) {
      return;
    }
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    await getCurrentWindow().close();
  }

  function onTabDragStart(event: DragEvent, id: string): void {
    dragId = id;
    event.dataTransfer?.setData("text/plain", id);
    if (event.dataTransfer) {
      event.dataTransfer.effectAllowed = "move";
    }
  }

  function onTabDrop(event: DragEvent, index: number): void {
    event.preventDefault();
    const id = dragId ?? event.dataTransfer?.getData("text/plain") ?? "";
    dragId = null;
    if (id) {
      sessions.reorder(id, index);
    }
  }

  function tabStyle(index: number): string {
    const cell = layout.cells[index];
    if (!gridActive || !cell || !isLayoutValid(layout)) {
      return "";
    }
    return `grid-column:${cell.column + 1} / span ${cell.spanX};grid-row:${cell.row + 1} / span ${cell.spanY};`;
  }

  function seamAvailablePx(axis: Axis): number {
    const rect = panes?.getBoundingClientRect();
    if (!rect) {
      return 0;
    }
    const count = axis === "columns" ? layout.columns : layout.rows;
    const size = axis === "columns" ? rect.width : rect.height;
    return Math.max(0, size - SEAM_GAP * Math.max(0, count - 1));
  }

  function commitTracks(axis: Axis, weights: number[]): void {
    trackSizes = {
      ...trackSizes,
      [trackKey]: { ...tracks, [axis]: weights },
    };
  }

  function beginSeamDrag(axis: Axis, index: number, event: PointerEvent): void {
    if (event.button !== 0) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    const element = event.currentTarget as HTMLElement;
    element.setPointerCapture?.(event.pointerId);
    seamDrag = {
      axis,
      index,
      pointerId: event.pointerId,
      start: axis === "columns" ? event.clientX : event.clientY,
      startTracks: [...tracks[axis]],
      availablePx: seamAvailablePx(axis),
      element,
    };
  }

  function moveSeam(event: PointerEvent): void {
    const drag = seamDrag;
    if (!drag || event.pointerId !== drag.pointerId) {
      return;
    }
    event.preventDefault();
    const delta =
      (drag.axis === "columns" ? event.clientX : event.clientY) - drag.start;
    commitTracks(
      drag.axis,
      resizeTracks(
        drag.startTracks,
        drag.index,
        delta,
        drag.availablePx,
        MIN_TRACK_PX,
      ),
    );
  }

  function endSeam(event: PointerEvent): void {
    const drag = seamDrag;
    if (!drag || event.pointerId !== drag.pointerId) {
      return;
    }
    drag.element.releasePointerCapture?.(event.pointerId);
    seamDrag = null;
  }

  function nudgeSeam(axis: Axis, index: number, event: KeyboardEvent): void {
    const step = event.shiftKey ? 48 : 16;
    const decrease = axis === "columns" ? "ArrowLeft" : "ArrowUp";
    const increase = axis === "columns" ? "ArrowRight" : "ArrowDown";
    if (event.key !== decrease && event.key !== increase) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    commitTracks(
      axis,
      resizeTracks(
        tracks[axis],
        index,
        event.key === decrease ? -step : step,
        seamAvailablePx(axis),
        MIN_TRACK_PX,
      ),
    );
  }

  function resetTracks(): void {
    const next = { ...trackSizes };
    delete next[trackKey];
    trackSizes = next;
  }

  function seamStyle(axis: Axis, index: number, fraction: number): string {
    const count = axis === "columns" ? layout.columns : layout.rows;
    const offset = `calc((100% - ${SEAM_GAP * Math.max(0, count - 1)}px) * ${fraction.toFixed(6)} + ${SEAM_GAP * index + SEAM_GAP / 2}px - 5px)`;
    return axis === "columns" ? `left:${offset};` : `top:${offset};`;
  }
</script>

<section
  class="workspace"
  class:fullscreen
  class:controls-visible={controlsRevealed}
  aria-label="Session workspace"
  onpointermove={onWorkspacePointerMove}
>
  {#if fullscreen}
    <div
      class="top-reveal"
      aria-hidden="true"
      onpointerenter={revealControls}
    ></div>
  {/if}
  <header
    class="workspace-bar"
    data-tauri-drag-region
    onpointerenter={revealControls}
    onpointerleave={scheduleHideControls}
    ondblclick={onHeaderDoubleClick}
    inert={fullscreen && !controlsRevealed}
    aria-hidden={fullscreen && !controlsRevealed ? "true" : undefined}
  >
    {#if standalone}
      <div
        class="drag-handle"
        data-tauri-drag-region
        title="Drag window"
        role="presentation"
      ></div>
    {/if}
    <div
      class="tabs"
      data-tauri-drag-region
      role="tablist"
      aria-label="Sessions"
    >
      {#each sessionsInWorkspace as session, index (session.id)}
        {@const server = serverFor(session.serverId)}
        <button
          type="button"
          role="tab"
          aria-selected={session.id === sessions.activeId}
          class="tab"
          class:active={session.id === sessions.activeId}
          draggable="true"
          title={`${session.serverName} — ${session.state}`}
          onclick={() => sessions.select(session.id)}
          onauxclick={(event) => {
            if (event.button === 1) {
              event.preventDefault();
              void sessions.close(session.id);
            }
          }}
          oncontextmenu={(event) => menuFor(session, event)}
          ondragstart={(event) => onTabDragStart(event, session.id)}
          ondragover={(event) => event.preventDefault()}
          ondrop={(event) => onTabDrop(event, index)}
        >
          {#if sessions.showIcons && server}
            <ServerIcon {server} size={16} />
          {/if}
          {#if server?.colorHex}
            <span class="colour" style:background={server.colorHex} aria-hidden="true"></span>
          {/if}
          <span class="dot" class:connected={session.state === "connected"} class:failed={session.state === "failed"}></span>
          <span class="label">{session.serverName}</span>
          {#if sessions.showReconnect && (session.state === "failed" || session.state === "disconnected")}
            <span
              class="tab-action"
              role="button"
              tabindex="0"
              title="Reconnect"
              onclick={(event) => {
                event.stopPropagation();
                void sessions.reconnect(session.id);
              }}
              onkeydown={(event) => {
                if (event.key === "Enter") {
                  event.stopPropagation();
                  void sessions.reconnect(session.id);
                }
              }}
            >
              ↻
            </span>
          {/if}
          {#if sessions.showClose}
            <span
              class="tab-action"
              role="button"
              tabindex="0"
              title="Close tab"
              onclick={(event) => {
                event.stopPropagation();
                void sessions.close(session.id);
              }}
              onkeydown={(event) => {
                if (event.key === "Enter") {
                  event.stopPropagation();
                  void sessions.close(session.id);
                }
              }}
            >
              ×
            </span>
          {/if}
        </button>
      {/each}
    </div>

    <div class="workspace-actions" data-tauri-drag-region>
      <Button
        size="sm"
        variant={gridActive ? "primary" : "secondary"}
        disabled={sessionsInWorkspace.length < 2}
        title="Toggle grid mode"
        onclick={() => void sessions.setGridMode(!sessions.gridMode)}
      >
        <Icon name="servers" size={14} /> Grid
      </Button>
      {#if gridActive}
        <div class="layout-wrap">
          <Button size="sm" variant="secondary" title="Snap layout" onclick={() => (layoutOpen = !layoutOpen)}>
            Layout
          </Button>
          {#if layoutOpen}
            <div class="layout-pop" role="menu">
              {#each layoutOptions as option (option.id)}
                <button
                  type="button"
                  role="menuitem"
                  class:active={sessions.layout === option.id}
                  onclick={() => {
                    layoutOpen = false;
                    void sessions.setLayout(option.id);
                  }}
                >
                  <span
                    class="thumb"
                    style={`grid-template-columns:repeat(${resolveLayout(option.id, sessionsInWorkspace.length).columns},1fr);grid-template-rows:repeat(${resolveLayout(option.id, sessionsInWorkspace.length).rows},1fr);`}
                  >
                    {#each resolveLayout(option.id, sessionsInWorkspace.length).cells as cell, index (index)}
                      <i
                        style={`grid-column:${cell.column + 1} / span ${cell.spanX};grid-row:${cell.row + 1} / span ${cell.spanY};`}
                      ></i>
                    {/each}
                  </span>
                  {option.label}
                </button>
              {/each}
            </div>
          {/if}
        </div>
      {/if}
      <Button
        size="sm"
        variant="secondary"
        title="Session display: resolution and virtual monitors"
        disabled={!activeRdp}
        onclick={() => sessions.openDisplay(active?.id ?? null)}
      >
        <Icon name="maximize" size={14} /> Display
      </Button>
      {#if focused}
        <Button size="sm" variant="secondary" onclick={() => sessions.leaveFocus()}>
          All tabs
        </Button>
      {/if}
      {#if active && active.state === "connected"}
        <Button size="sm" variant="secondary" onclick={() => void sessions.cancel(active.id)}>
          Disconnect
        </Button>
      {/if}
      <Button size="sm" variant="secondary" title="Send Ctrl+Alt+Del" onclick={() => void sessions.sendCtrlAltDel()} disabled={!active || active.state !== "connected"}>
        Ctrl+Alt+Del
      </Button>
      {#if activeVnc && active}
        <select
          class="special"
          aria-label="Special keys"
          value=""
          disabled={active.state !== "connected"}
          onchange={(event) => {
            const value = event.currentTarget.value;
            if (value) {
              void sessions.sendSpecial(
                active.id,
                value as "ctrlAltDel" | "ctrlEsc" | "altF4",
              );
            }
            event.currentTarget.value = "";
          }}
        >
          <option value="">Keys…</option>
          <option value="ctrlAltDel">Ctrl+Alt+Del</option>
          <option value="ctrlEsc">Ctrl+Esc</option>
          <option value="altF4">Alt+F4</option>
        </select>
      {/if}
      <Button size="sm" variant="secondary" title="Toggle full screen (F11)" onclick={() => void toggleFullscreen()}>
        <Icon name={fullscreen ? "restore" : "maximize"} size={14} />
      </Button>
    </div>

    {#if standalone}
      <div class="window-controls" class:ready={windowControlsReady}>
        <button
          type="button"
          class="window-control"
          title={i18n.t("titlebar.minimize")}
          aria-label={i18n.t("titlebar.minimize")}
          onclick={() => void minimizeCurrentWindow()}
        >
          <Icon name="minimize" size={14} />
        </button>
        <button
          type="button"
          class="window-control"
          title={maximized ? i18n.t("titlebar.restore") : i18n.t("titlebar.maximize")}
          aria-label={maximized ? i18n.t("titlebar.restore") : i18n.t("titlebar.maximize")}
          onclick={() => void toggleMaximizeWindow()}
          oncontextmenu={(event) => {
            event.preventDefault();
            void toggleMaximizeWindow();
          }}
        >
          <Icon name={maximized ? "restore" : "maximize"} size={13} />
        </button>
        <button
          type="button"
          class="window-control close"
          title={i18n.t("titlebar.close")}
          aria-label={i18n.t("titlebar.close")}
          onclick={() => void closeWindow()}
        >
          <Icon name="close" size={14} />
        </button>
      </div>
    {/if}
  </header>

  <div class="content">
    {#if sessionsInWorkspace.length === 0}
      <div class="empty">
        <h2>No sessions in this window</h2>
        {#if standalone}
          <Button variant="secondary" onclick={() => void closeDetachedWindow()}>Close window</Button>
        {/if}
      </div>
    {:else}
      <div
        class="panes"
        class:dragging={seamDrag !== null}
        bind:this={panes}
        style={gridStyle}
      >
        {#if gridActive}
          {#each sessionsInWorkspace as session, index (session.id)}
            <div class="cell" style={tabStyle(index)}>
              <SessionPane
                {session}
                frame={sessions.frames[session.id] ?? null}
                onfocus={() => sessions.select(session.id)}
                onclose={() => void sessions.close(session.id)}
              />
            </div>
          {/each}
          {#if !fullscreen}
            {#each columnSeams as seam (seam.index)}
              <!-- A focusable separator is the ARIA window-splitter pattern. -->
              <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
              <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
              <div
                class="seam vertical"
                class:active={seamDrag?.axis === "columns" &&
                  seamDrag.index === seam.index}
                role="separator"
                aria-orientation="vertical"
                aria-label="Resize session columns"
                aria-valuemin="0"
                aria-valuemax="100"
                aria-valuenow={Math.round(seam.fraction * 100)}
                tabindex="0"
                title="Drag to resize · double-click to reset"
                style={seamStyle("columns", seam.index, seam.fraction)}
                onpointerdown={(event) =>
                  beginSeamDrag("columns", seam.index, event)}
                onpointermove={moveSeam}
                onpointerup={endSeam}
                onpointercancel={endSeam}
                onkeydown={(event) =>
                  nudgeSeam("columns", seam.index, event)}
                ondblclick={resetTracks}
              ></div>
            {/each}
            {#each rowSeams as seam (seam.index)}
              <!-- A focusable separator is the ARIA window-splitter pattern. -->
              <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
              <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
              <div
                class="seam horizontal"
                class:active={seamDrag?.axis === "rows" &&
                  seamDrag.index === seam.index}
                role="separator"
                aria-orientation="horizontal"
                aria-label="Resize session rows"
                aria-valuemin="0"
                aria-valuemax="100"
                aria-valuenow={Math.round(seam.fraction * 100)}
                tabindex="0"
                title="Drag to resize · double-click to reset"
                style={seamStyle("rows", seam.index, seam.fraction)}
                onpointerdown={(event) =>
                  beginSeamDrag("rows", seam.index, event)}
                onpointermove={moveSeam}
                onpointerup={endSeam}
                onpointercancel={endSeam}
                onkeydown={(event) => nudgeSeam("rows", seam.index, event)}
                ondblclick={resetTracks}
              ></div>
            {/each}
          {/if}
        {:else}
          {@const shown = focused ?? active}
          {#if shown}
            <SessionPane
              session={shown}
              frame={sessions.frames[shown.id] ?? null}
              onfocus={() => sessions.select(shown.id)}
              onclose={() => void sessions.close(shown.id)}
            />
          {/if}
        {/if}
      </div>
    {/if}
  </div>
</section>

{#if menu}
  <ContextMenu x={menu.x} y={menu.y} items={menu.items} onclose={() => (menu = null)} />
{/if}

<style>
  .workspace {
    position: fixed;
    inset: 0;
    z-index: 800;
    display: flex;
    flex-direction: column;
    background: var(--hr-background);
    color: var(--hr-background-text);
  }

  .workspace-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 42px;
    padding: 5px 8px;
    background: color-mix(in srgb, var(--hr-primary-dark) 82%, var(--hr-background));
    border-bottom: 1px solid var(--hr-border);
    user-select: none;
  }

  /* Immersive full screen: the session reaches every rim and the header is
     tucked away. Moving the pointer to the top edge reveals it again. */
  .workspace.fullscreen .workspace-bar {
    position: absolute;
    top: 0;
    right: 0;
    left: 0;
    z-index: 3;
    transform: translateY(-100%);
    transition: transform 160ms ease;
    box-shadow: 0 10px 26px rgb(0 0 0 / 35%);
  }

  .workspace.fullscreen.controls-visible .workspace-bar {
    transform: translateY(0);
  }

  .top-reveal {
    position: absolute;
    top: 0;
    right: 0;
    left: 0;
    z-index: 2;
    height: 10px;
  }

  .workspace.fullscreen .content {
    padding: 0;
  }

  .workspace.fullscreen :global(.pane) {
    border: 0;
    border-radius: 0;
  }

  .drag-handle {
    width: 16px;
    align-self: stretch;
    flex: none;
    cursor: move;
  }

  .window-controls {
    display: flex;
    align-self: stretch;
    flex: none;
    margin: -5px -8px -5px 0;
  }

  .window-control {
    width: 40px;
    border: 0;
    background: transparent;
    color: color-mix(in srgb, var(--hr-background-text) 66%, transparent);
    display: grid;
    place-items: center;
  }

  .window-control:hover {
    background: color-mix(in srgb, var(--hr-background-text) 12%, transparent);
    color: var(--hr-background-text);
  }

  .window-control.close:hover {
    background: var(--hr-danger);
    color: #fff;
  }

  .window-controls:not(.ready) {
    opacity: 0.7;
  }

  .tabs {
    display: flex;
    gap: 3px;
    overflow-x: auto;
    flex: 1;
    min-width: 0;
    scrollbar-width: thin;
  }

  .tab {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-width: 110px;
    max-width: 230px;
    padding: 4px 7px;
    border: 1px solid transparent;
    border-radius: 6px;
    background: transparent;
    color: color-mix(in srgb, var(--hr-background-text) 64%, transparent);
    font-size: 12px;
    white-space: nowrap;
  }

  .tab.active {
    background: color-mix(in srgb, var(--hr-accent-mid) 20%, transparent);
    border-color: color-mix(in srgb, var(--hr-accent-mid) 52%, transparent);
    color: var(--hr-background-text);
  }

  .tab .label {
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
  }

  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: #cf9b3c;
    flex: none;
  }

  .colour {
    width: 6px;
    height: 16px;
    border-radius: 2px;
    flex: none;
  }

  .dot.connected {
    background: #49b675;
  }

  .dot.failed {
    background: #d05a5a;
  }

  .tab-action {
    border: 0;
    background: transparent;
    color: inherit;
    padding: 0 2px;
    border-radius: 3px;
    opacity: 0.65;
    font-size: 12px;
  }

  .tab-action:hover {
    opacity: 1;
    background: color-mix(in srgb, var(--hr-background-text) 12%, transparent);
  }

  .workspace-actions {
    display: flex;
    align-items: center;
    gap: 5px;
    flex: none;
  }

  .special {
    height: 26px;
    border-radius: 5px;
    border: 1px solid var(--hr-border);
    background: color-mix(in srgb, var(--hr-primary-dark) 58%, var(--hr-background));
    color: inherit;
    font-size: 11px;
  }

  .layout-wrap {
    position: relative;
  }

  .layout-pop {
    position: absolute;
    top: calc(100% + 4px);
    right: 0;
    z-index: 900;
    width: 220px;
    max-height: 320px;
    overflow: auto;
    padding: 5px;
    border-radius: 7px;
    border: 1px solid var(--hr-border);
    background: color-mix(in srgb, var(--hr-primary-mid) 94%, var(--hr-background));
    box-shadow: var(--hr-shadow);
  }

  .layout-pop button {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 5px;
    border: 0;
    border-radius: 5px;
    background: transparent;
    color: inherit;
    font-size: 11px;
    text-align: left;
  }

  .layout-pop button:hover,
  .layout-pop button.active {
    background: color-mix(in srgb, var(--hr-accent-mid) 20%, transparent);
  }

  .thumb {
    display: grid;
    gap: 1px;
    width: 34px;
    height: 24px;
    flex: none;
    padding: 2px;
    border: 1px solid var(--hr-border);
    border-radius: 3px;
  }

  .thumb i {
    background: color-mix(in srgb, var(--hr-accent-light) 55%, transparent);
    border-radius: 1px;
  }

  .content {
    flex: 1;
    min-height: 0;
    padding: 7px;
    display: flex;
  }

  .panes {
    flex: 1;
    min-height: 0;
    position: relative;
  }

  .panes.dragging {
    user-select: none;
  }

  /* The gutter between panes doubles as a drag handle: the hit area is wider
     than the visual gap, and the divider only lights up on hover, focus or
     while dragging so idle grids stay calm. */
  .seam {
    position: absolute;
    z-index: 2;
    display: flex;
    align-items: center;
    justify-content: center;
    touch-action: none;
  }

  .seam.vertical {
    top: 0;
    width: 10px;
    height: 100%;
    cursor: col-resize;
  }

  .seam.horizontal {
    left: 0;
    width: 100%;
    height: 10px;
    cursor: row-resize;
  }

  .seam::before {
    content: "";
    border-radius: 2px;
    background: transparent;
    transition: background 120ms ease;
  }

  .seam.vertical::before {
    width: 2px;
    height: 100%;
  }

  .seam.horizontal::before {
    width: 100%;
    height: 2px;
  }

  .seam:hover::before,
  .seam:focus-visible::before,
  .seam.active::before {
    background: color-mix(in srgb, var(--hr-accent-mid) 72%, transparent);
  }

  .seam:focus-visible {
    outline: none;
  }

  .cell {
    min-width: 0;
    min-height: 0;
    display: flex;
  }

  .cell > :global(.pane) {
    flex: 1;
  }

  .empty {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    color: color-mix(in srgb, var(--hr-background-text) 72%, transparent);
  }

  .empty h2 {
    font-size: 18px;
    color: var(--hr-background-text);
  }
</style>
