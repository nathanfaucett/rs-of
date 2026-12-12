# Logger

Logger is an offline-first personal log for Diary, Meals, Walks, Kid Counts, and Bowel Movements. Create a Log without signing in, then add timestamped Entries, images, and Summaries. History can group records by day, week, or month without changing them.

Run `pnpm frontend:prepare` from the repository root, then `pnpm --filter @ofsdk/logger dev`. Open the URL that Portless prints. Use `pnpm --filter @ofsdk/logger test:offline` to check the production build and offline workflows in Chromium.

## Navigation

- **Logs** shows your existing logs. Select one to view its history and add entries or summaries.
- **New Log** creates a log from a template or from scratch. You can change its fields and reminder schedule in **Log Settings**.
- **Settings** controls account synchronization and notifications for this browser. Log schedules do not enable browser notifications automatically.

## Data and reminders

- Logger keeps records in the local `logger` SQL database and image bytes in the local `logger-attachments` File System. Sign-out does not erase either. Clearing browser site data can remove local data.
- Sign in to a configured Node to synchronize SQL records and image files through Storage. Records and images report status separately. If a record arrives before its image, Logger shows a pending or unavailable message and retries the read after image sync. Use `pnpm --filter @ofsdk/logger test:sync` to exercise the signed-in workflows in Chromium.
- Logger does not encrypt application data. OIDC controls access; the Storage operator can read synchronized records and images.
- Reminder schedules do not restrict logging. Enable browser notifications explicitly in each browser. Delivery is best effort while Logger is open. There are no closed-browser alerts, exact alarms, or push notifications.
