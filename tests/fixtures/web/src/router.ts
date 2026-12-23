import render from "./render";
import * as util from "./util";

/** Sends each request to the handler that matches its path. */
export class Router {
  routes: string[] = [];

  add(path: string) {
    this.routes.push(util.normalizePath(path));
    return this.dispatchAll();
  }

  dispatchAll() {
    return this.routes.map((route) => render(route));
  }
}
