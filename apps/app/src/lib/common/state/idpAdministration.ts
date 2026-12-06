import type {
  CreateApplicationRequest,
  GetApplicationRequest,
  Application as IdpApplication,
  Key,
  ListApplicationsRequest,
  ListClientKeysRequest,
  ListConsentsRequest,
  OAuth2UserConsent,
  UpdateApplicationRequest,
} from "@ofsdk/idp-client";
import { idpApi } from "./idpClient.svelte";

export type Application = IdpApplication;
export type Consent = OAuth2UserConsent;
export type ClientKey = Key;

export const idpAdministration = {
  listApplications(request: ListApplicationsRequest) {
    return idpApi.listApplications(request);
  },
  getApplication(request: GetApplicationRequest) {
    return idpApi.getApplication(request);
  },
  createApplication(request: CreateApplicationRequest) {
    return idpApi.createApplication(request);
  },
  updateApplication(request: UpdateApplicationRequest) {
    return idpApi.updateApplication(request);
  },
  listConsents(request: ListConsentsRequest) {
    return idpApi.listConsents(request);
  },
  listClientKeys(request: ListClientKeysRequest) {
    return idpApi.listClientKeys(request);
  },
};
