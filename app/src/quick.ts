import { mount } from "svelte";
import "./styles.css";
import Quick from "./Quick.svelte";
import { trackActivity } from "./lib/api";
import { installTips } from "./lib/tips";
import { markPlatform } from "./lib/platform";

markPlatform("quick");
trackActivity();
installTips();
const app = mount(Quick, { target: document.getElementById("app")! });
export default app;
