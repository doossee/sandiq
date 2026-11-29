import { mount } from "svelte";
import "./styles.css";
import Quick from "./Quick.svelte";
import { trackActivity, dismissibleTips } from "./lib/api";

trackActivity();
dismissibleTips();
const app = mount(Quick, { target: document.getElementById("app")! });
export default app;
