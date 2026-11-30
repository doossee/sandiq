import { mount } from "svelte";
import "./styles.css";
import App from "./App.svelte";
import { trackActivity, dismissibleTips } from "./lib/api";
import { markPlatform } from "./lib/platform";

markPlatform("main");
trackActivity();
dismissibleTips();
const app = mount(App, { target: document.getElementById("app")! });
export default app;
