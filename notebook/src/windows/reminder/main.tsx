import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "../../design/base.css";
import { ReminderApp } from "./ReminderApp";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <ReminderApp />
  </StrictMode>,
);
