import { mount } from "svelte";
import App from "./App.svelte";
import "./app.css";

// The web view's own right-click menu (Back, Reload, Print) has no place in
// the app. Text boxes keep theirs, for cut, copy and paste.
window.addEventListener("contextmenu", (event) => {
  const target = event.target;
  if (!(target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement)) {
    event.preventDefault();
  }
});

mount(App, { target: document.getElementById("app")! });
