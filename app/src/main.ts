import { mount } from "svelte";
import "./styles.css";
import App from "./App.svelte";
import { trackActivity } from "./lib/api";

trackActivity();
const app = mount(App, { target: document.getElementById("app")! });
export default app;
