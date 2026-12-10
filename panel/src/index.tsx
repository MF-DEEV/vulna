import "./styles/fonts.css";
import "./styles/tokens.css";
import "./styles/app.css";
import "./styles/tour.css";
import { render } from "solid-js/web";
import { App } from "./App";

const root = document.getElementById("root");
if (!root) throw new Error("missing #root element");
render(() => <App />, root);
