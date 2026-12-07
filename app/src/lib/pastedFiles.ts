/**
 * The files in a paste. `files` and the file entries of `items` are two views
 * of the same files, so reading both attached each pasted image twice. Use
 * `items` only when `files` is empty.
 */
export function pastedFiles(data: Pick<DataTransfer, "files" | "items">): File[] {
  const files = Array.from(data.files ?? []);
  if (files.length > 0) return files;
  return Array.from(data.items ?? [])
    .filter((item) => item.kind === "file")
    .map((item) => item.getAsFile())
    .filter((file): file is File => !!file);
}
