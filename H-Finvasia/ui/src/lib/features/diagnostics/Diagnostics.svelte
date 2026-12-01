<script lang="ts">
  import { onMount } from "svelte";
  import Badge from "../../components/Badge.svelte";
  import {
    api,
    events,
    type AppInfo,
    type KiteStatusDto,
    type SessionInfo,
    type StatusDto,
  } from "../../api";

  interface Props {
    status: StatusDto | null;
    info: AppInfo | null;
    session: SessionInfo | null;
    busy: boolean;
    onlive: () => void;
  }
  let { status, info, session, busy, onlive }: Props = $props();

  let kite = $state<KiteStatusDto | null>(null);
  let kiteBusy = $state(false);
  let kiteError = $state<string | null>(null);

  async function loadKite() {
    try {
      kite = await api.kiteStatus();
      kiteError = null;
    } catch (error) {
      kiteError = String(error);
    }
  }

  async function reloadKite() {
    kiteBusy = true;
    kiteError = null;
    try {
      kite = await api.kiteReload();
    } catch (error) {
      kiteError = String(error);
    } finally {
      kiteBusy = false;
    }
  }

  onMount(() => {
    void loadKite();
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void events
      .onKiteStatus((next) => {
        if (!disposed) kite = next;
      })
      .then((off) => {
        if (disposed) off();
        else {
          unlisten = off;
        }
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  });

  const connected = $derived(status?.connected ?? false);
  const sessionReady = $derived(
    session !== null && (session.has_stored_token || session.has_credentials),
  );

  const kiteTone = $derived(
    kite?.ready ? "ok" : kite?.session_state === "rejected" ? "err" : "warn",
  );
  const kiteLabel = $derived(
    kite === null
      ? "checking?"
      : kite.connected
        ? "connected"
        : kite.ready
          ? "ready"
          : kite.session_state,
  );

  const sourceLabel = $derived(
    session === null
      ? "checking?"
      : session.source === "env"
        ? "token from FV_ACCESS_TOKEN"
        : session.source === "stored"
          ? "persisted session (MongoDB)"
          : session.source === "login"
            ? "will log in with TOTP"
            : "no credentials",
  );
</script>

<div class="stack">
  <div class="section">
    <h3>Feed</h3>
    <div class="row" style="margin-bottom: 10px">
      <Badge
        label={connected ? `connected (${status?.source})` : "disconnected"}
        tone={connected ? "ok" : "warn"}
        dot
      />
      <Badge label={`backend: ${status?.backend ?? "?"}`} tone={status?.backend === "mongo" ? "ok" : "warn"} />
      <Badge label={`${status?.instruments?.toLocaleString() ?? 0} instruments`} />
      <Badge label={`${status?.watched ?? 0} watching`} />
    </div>
    <p class="hint" style="margin-top: 10px">
      The feed starts with the live session below. There is no bundled replay switch in the UI;
      demo captures remain available to the headless CLI and CI.
    </p>
  </div>

  <div class="section">
    <h3>Live feed</h3>
    <div class="row" style="margin-bottom: 10px">
      <Badge
        label={sourceLabel}
        tone={sessionReady ? "ok" : "err"}
        dot
      />
    </div>
    <dl class="kv" style="margin-bottom: 10px">
      <dt>User id</dt>
      <dd>{session?.uid || "?"}</dd>
      <dt>Account id</dt>
      <dd>{session?.actid || "?"}</dd>
      <dt>Stored session</dt>
      <dd>{session?.has_stored_token ? `yes (${session.stored_date ?? "date unknown"})` : "no"}</dd>
      <dt>Credential file</dt>
      <dd>{session?.has_credentials ? "found" : "not found"}</dd>
    </dl>
    <div class="row">
      <button class="primary" disabled={busy || !sessionReady} onclick={onlive}>
        {busy ? "Connecting?" : "Connect live"}
      </button>
    </div>
    <p class="hint" style="margin-top: 10px">
      Uses the session persisted in <code>STOCK.CONFIGS_GLOBAL</code> when it still validates.
      Otherwise it runs the fv-client TOTP login with <code>fv-cred.json</code> and writes the fresh
      token and date back to <code>CONFIGS_GLOBAL</code>.
    </p>
  </div>

  <div class="section">
    <h3>Kite feed</h3>
    <div class="row" style="margin-bottom: 10px">
      <Badge label={kiteLabel} tone={kiteTone} dot />
      <Badge label={kite?.ws_host ?? "wss://ws.zerodha.com/"} />
      <Badge label={`${kite?.instruments?.toLocaleString() ?? 0} mapped`} />
      <Badge label={`${kite?.subscribed ?? 0} subscribed`} />
      <Badge label={`user ${kite?.user_id ?? "?"}`} />
    </div>
    <dl class="kv" style="margin-bottom: 10px">
      <dt>Session</dt>
      <dd>{kite?.session_state ?? "checking"}</dd>
      <dt>Socket</dt>
      <dd>{kite?.connected ? "connected" : "not connected"}</dd>
      <dt>Secondary capacity</dt>
      <dd>{kite?.secondary_capacity?.toLocaleString() ?? 0}</dd>
    </dl>
    <p class="hint">{kite?.message ?? "Reading the persisted Kite session keys."}</p>
    {#if kite?.last_error}
      <p class="hint down" style="word-break: break-word">{kite.last_error}</p>
    {/if}
    {#if kiteError}
      <p class="hint down" style="word-break: break-word">{kiteError}</p>
    {/if}
    <div class="row" style="margin-top: 10px">
      <button disabled={kiteBusy} onclick={reloadKite}>
        {kiteBusy ? "Checking?" : "Reload Kite session"}
      </button>
    </div>
    <p class="hint">
      The app adopts the web session already persisted in
      <code>STOCK.CONFIGS_GLOBAL.LATEST_KITE_ENC_KEY</code>; it never logs in on its own. When the
      session is accepted, Kite-mapped fragments stream from Kite and everything else stays on
      Shoonya. If the session is rejected, those instruments use the default broker and the status
      bar shows <code>broker fallback</code>. Refresh the token externally, click reload, then
      <strong>Connect live</strong> so the running socket adopts the new session.
    </p>
  </div>

  <div class="section">
    <h3>Runtime</h3>
    <dl class="kv">
      <dt>Build</dt>
      <dd>{status?.build ?? "?"}</dd>
      <dt>Version</dt>
      <dd>{info?.version ?? "?"}</dd>
      <dt>Source</dt>
      <dd>{status?.source ?? "?"}</dd>
      <dt>Frames ingested</dt>
      <dd>{status?.frames_total?.toLocaleString() ?? 0}</dd>
      <dt>Decode errors</dt>
      <dd>{status?.frames_error ?? 0}</dd>
      <dt>Frames / second</dt>
      <dd>{status?.frames_per_sec ?? 0}</dd>
      <dt>Watch limit</dt>
      <dd>{status?.watch_limit ?? 0}</dd>
    </dl>
    {#if status?.last_error}
      <p class="hint down" style="margin-top: 10px; word-break: break-word">{status.last_error}</p>
    {/if}
  </div>

  <div class="section">
    <h3>Not implemented yet</h3>
    <p class="hint">
      Order entry, order/trade/position books and holdings are the next slice. They need the
      write-side REST routes and are intentionally absent rather than faked.
    </p>
  </div>
</div>
