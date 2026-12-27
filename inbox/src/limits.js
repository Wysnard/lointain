// In a file of their own: Cloudflare refuses a Worker whose main file exports anything but handlers.

/** Reports are deleted after this many days. */
export const KEEP_DAYS = 90;
/** Reports taken in one day, from everyone together: a flood ends here, not in the database's limits. */
export const PER_DAY = 300;
