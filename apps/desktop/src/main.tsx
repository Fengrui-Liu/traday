import "./lib/i18n"
import { createRoot } from "react-dom/client"
import "@openuidev/react-ui/styles/index.css"
import { tr } from "./lib/i18n"
import "./styles/base.css"
import "./styles/shared.css"
import "./styles/workspace.css"
import "./styles/window-chrome.css"
import "./openui/finance.css"
import "./features/journal/journal.css"
import "./features/news/news.css"
import { boot } from "./app/workspaceSession"
import { App } from "./app/App"
import { Button } from "@openuidev/react-ui"

const root = createRoot(document.getElementById("root")!)
const startup =
  import.meta.env.MODE === "native" ? import("../tests/native").then((t) => t.bootNative()) : boot()
startup
  .then((setup) => root.render(<App setup={setup} />))
  .catch((error) =>
    root.render(
      <section className="notice">
        <h2>{tr("nav.bootErrorTitle")}</h2>
        <p>{String(error)}</p>
        <Button size="small" variant="tertiary" onClick={() => location.reload()}>
          {tr("nav.reload")}
        </Button>
      </section>,
    ),
  )
