import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";
import Snip from "./Snip.svelte";
import RecFrame from "./RecFrame.svelte";
import { connectLang } from "./lib/i18n.svelte";

// One bundle, three kinds of windows – picked by the Tauri window label.
type Internals = { metadata?: { currentWindow?: { label?: string } } };
const internals = (window as unknown as { __TAURI_INTERNALS__?: Internals }).__TAURI_INTERNALS__;
const label = internals?.metadata?.currentWindow?.label ?? new URLSearchParams(location.search).get("view") ?? "island";

const target = document.getElementById("app")!;
const Component = label.startsWith("snip") ? Snip : label === "recframe" ? RecFrame : App;

connectLang();
export default mount(Component, { target });

// Dev-only test hook for visual checks (stripped from production builds).
if (import.meta.env.DEV) {
  Promise.all([import("./lib/store.svelte"), import("./lib/daily.svelte")]).then(([s, d]) => {
    (window as unknown as { __island: unknown }).__island = { app: s.app, daily: d.daily };
  });
}
