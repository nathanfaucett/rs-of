import { appURL, backendURL, passwordManagerURL } from "./backend.mjs";

export const frontendEnv = {
  CHOKIDAR_USEPOLLING: "true",
  VITE_E2E_BACKEND_URL: backendURL,
  PUBLIC_IDP_BASE_URL: `${backendURL}/idp`,
  PUBLIC_DEVICE_BASE_URL: `${backendURL}/device`,
  PUBLIC_STORAGE_BASE_URL: `${backendURL}/storage`,
  PUBLIC_STORAGE_URL: `${backendURL}/storage`,
  PUBLIC_OIDC_CLIENT_ID: "01a22309-c40d-7c9e-a4a2-8780536ed7ae",
  PUBLIC_OIDC_APPLICATION_URI: `${appURL}/password-manager`,
  PUBLIC_OIDC_SCOPES: "openid profile email storage",
  PUBLIC_OIDC_REDIRECT_URI: `${passwordManagerURL}/callback`,
  PUBLIC_URL: appURL,
};

export const appEnv = {
  ...frontendEnv,
  PUBLIC_OIDC_CLIENT_ID: "01a22309-c40d-7a69-be00-aafa0eda997c",
  PUBLIC_MANAGEMENT_BASE_URL: `${backendURL}/management`,
  PUBLIC_OIDC_APPLICATION_URI: `${appURL}/local-login`,
  PUBLIC_OIDC_SCOPES: "openid profile email",
  PUBLIC_OIDC_REDIRECT_URI: `${appURL}/callback`,
};
