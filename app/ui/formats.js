// What kind of file an extension is: it picks the label colour and groups the input checkboxes.

export const INPUT_GROUPS = [
  ['StringVideoName', 'video', ['3gp', '3gpp', 'avi', 'bik', 'flv', 'm4v', 'mkv', 'mov', 'mp4', 'mpeg', 'mpg', 'ogv', 'rm', 'ts', 'vob', 'webm', 'wmv']],
  ['StringAudioName', 'audio', ['aac', 'aiff', 'ape', 'flac', 'm4a', 'm4b', 'mp3', 'oga', 'ogg', 'opus', 'wav', 'wma']],
  ['StringAnimatedImageName', 'image', ['gif']],
  ['StringImageName', 'image', ['arw', 'avif', 'bmp', 'cr2', 'dds', 'dng', 'exr', 'heic', 'ico', 'jfif', 'jpeg', 'jpg', 'nef', 'png', 'psd', 'raf', 'svg', 'tga', 'tif', 'tiff', 'webp']],
  ['StringDocumentName', 'document', ['doc', 'docx', 'odp', 'ods', 'odt', 'pdf', 'ppt', 'pptx', 'xls', 'xlsx']],
];

const KINDS = new Map(INPUT_GROUPS.flatMap(([, kind, extensions]) => extensions.map((ext) => [ext, kind])));

/** video, audio, image, document or other. */
export const kindOf = (ext) => KINDS.get(ext.toLowerCase()) ?? 'other';

export const extensionOf = (path) => {
  const name = fileName(path);
  const dot = name.lastIndexOf('.');
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : '';
};

export const fileName = (path) => path.split(/[\\/]/).pop();

/** A coloured format label: MOV, MP3. */
export function badge(ext, extraClass = '') {
  const label = document.createElement('span');
  label.className = `badge ${extraClass}`.trim();
  label.dataset.kind = kindOf(ext);
  label.textContent = ext ? ext.toUpperCase() : '?';
  return label;
}
