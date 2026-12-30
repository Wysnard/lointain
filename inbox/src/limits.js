// In a file of their own: Cloudflare refuses a Worker whose main file exports anything but handlers.

/** Reports are deleted after this many days. */
export const KEEP_DAYS = 90;
/** With `MAX_BODY` in index.js, 90 full days stay under the 500 MB a free database holds. */
/** Reports taken in one day, from everyone together: a flood ends here, not in the database's limits. */
export const PER_DAY = 150;
/** Reports taken in one day from a single sender IP so one IP cannot exhaust the global cap. */
export const PER_IP_DAY = 15;
