import { mount } from "svelte";
import "./styles.css";
import App from "./App.svelte";
import { trackActivity } from "./lib/api";
import { installTips } from "./lib/tips";
import { markPlatform, nativeContextMenuOnlyForText } from "./lib/platform";

markPlatform("main");
nativeContextMenuOnlyForText();
trackActivity();
installTips();
const app = mount(App, { target: document.getElementById("app")! });
export default app;
