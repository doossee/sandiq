import { mount } from "svelte";
import "./styles.css";
import App from "./App.svelte";
import { trackActivity } from "./lib/api";
import { installTips } from "./lib/tips";
import { markPlatform } from "./lib/platform";

markPlatform("main");
trackActivity();
installTips();
const app = mount(App, { target: document.getElementById("app")! });
export default app;
