// Workflow annotation escaping shared by Action installation and report execution.
/**
 * Encodes a workflow-command's *data* per GitHub's documented escaping so a message containing a
 * literal `%`, CR, or LF cannot be read as workflow-command syntax by the runner.
 *
 * This matters because both annotation helpers below carry untrusted text: an error message can
 * embed a path or identifier from the analyzed repository, and a warning can embed a diagnostic
 * derived from repository content. Without this encoding, a LF in that text would start what looks
 * like a second `::command` line in the log, letting analyzed-repository content forge additional
 * workflow commands. `%` must be encoded first -- encoding it after CR/LF would double-encode the
 * `%` those replacements just introduced.
 */
export function encodeAnnotationData(value) {
  return String(value).replaceAll("%", "%25").replaceAll("\r", "%0D").replaceAll("\n", "%0A");
}

/**
 * Emit a warning annotation through the supplied logger with workflow-control characters
 * escaped.
 */
export function warningAnnotation(message, log = console.log) {
  log(`::warning::${encodeAnnotationData(message)}`);
}

/**
 * Emit an escaped GitHub error annotation through the supplied logger.
 */
export function errorAnnotation(message, log = console.log) {
  log(`::error::${encodeAnnotationData(message)}`);
}
