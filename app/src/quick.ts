import { mount } from "svelte";
import "./styles.css";
import Quick from "./Quick.svelte";
import { trackActivity } from "./lib/api";
import { installTips } from "./lib/tips";
import { markPlatform, nativeContextMenuOnlyForText } from "./lib/platform";

markPlatform("quick");
nativeContextMenuOnlyForText();
trackActivity();
installTips();
const app = mount(Quick, { target: document.getElementById("app")! });
export default app;
