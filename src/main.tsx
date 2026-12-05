import { createRoot } from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import Panel from "./panel/Panel";
import Settings from "./settings/Settings";
import Viewer from "./viewer/Viewer";
import "./styles/theme.css";

// One bundle serves all three windows; the window label selects the screen.
const label = getCurrentWindow().label;

const container = document.getElementById("root");
if (!container) {
  throw new Error("missing #root element");
}

const root = createRoot(container);
if (label === "settings") {
  root.render(<Settings />);
} else if (label === "viewer") {
  root.render(<Viewer />);
} else {
  root.render(<Panel />);
}
