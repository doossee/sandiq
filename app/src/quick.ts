import { mount } from "svelte";
import "./styles.css";
import Quick from "./Quick.svelte";
import { trackActivity } from "./lib/api";

trackActivity();
const app = mount(Quick, { target: document.getElementById("app")! });
export default app;
