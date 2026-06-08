import { normalizePath } from "./util";

export default function renderPage(path: string) {
  return "<h1>" + normalizePath(path) + "</h1>";
}
