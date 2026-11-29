/// <reference types="vite/client" />

declare module "*.vue" {
  import type { DefineComponent } from "vue";
  const component: DefineComponent<object, object, unknown>;
  export default component;
}

/** The version from package.json, written into the bundle by vite.config.ts. */
declare const __APP_VERSION__: string;
