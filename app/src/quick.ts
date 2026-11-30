import { mount } from "svelte";
import "./styles.css";
import Quick from "./Quick.svelte";
import { trackActivity, dismissibleTips } from "./lib/api";
import { markPlatform } from "./lib/platform";

markPlatform("quick");
trackActivity();
dismissibleTips();
const app = mount(Quick, { target: document.getElementById("app")! });
export default app;
