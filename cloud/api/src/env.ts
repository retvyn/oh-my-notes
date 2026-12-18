import type { Account } from "./account";
import type { Blobs } from "./blobs";
import type { Library } from "./library";
import type { Limiter } from "./limiter";

export interface Env {
  DB: D1Database;
  OBJECTS: R2Bucket;
  BLOBS?: DurableObjectNamespace<Blobs>;
  LIBRARY: DurableObjectNamespace<Library>;
  ACCOUNT: DurableObjectNamespace<Account>;
  LIMITER: DurableObjectNamespace<Limiter>;
  ENVIRONMENT: string;
  GOOGLE_CLIENT_IDS: string;
  GOOGLE_DESKTOP_CLIENT_ID?: string;
  GOOGLE_DESKTOP_CLIENT_SECRET?: string;
  APPLE_CLIENT_IDS?: string;
  APPLE_P8?: string;
  APPLE_KEY_ID?: string;
  APPLE_TEAM_ID?: string;
  EMAIL?: SendEmail;
  EMAIL_FROM?: string;
  EMAIL_CODE_SECRET?: string;
  DEV_AUTH?: string;
  TEST_AUTH_SECRET?: string;
  PUBLIC_API: string;
  PUBLIC_WEB?: string;
  SIGNUP?: string;
  E2EE?: string;
  MIN_APP?: string;
  MODE?: string;
  OH_MY_NOTES_KEY?: string;
  OH_MY_NOTE_KEY?: string;
  QUOTA_BYTES?: string;
  LOCATION_HINT?: string;
  ALLOWED_ORIGINS?: string;
  SERVER_VERSION?: string;
  CF_VERSION_METADATA?: { id: string; tag?: string; timestamp?: string };
}
