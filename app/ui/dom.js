/** `element('button', { className: 'x' }, child, 'text')`. */
export function element(tag, properties = {}, ...children) {
  const node = Object.assign(document.createElement(tag), properties);
  node.append(...children);
  return node;
}

/** An icon from the sprite in index.html. */
export function icon(name) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('class', 'icon');
  svg.setAttribute('aria-hidden', 'true');
  const use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
  use.setAttribute('href', `#i-${name}`);
  svg.append(use);
  return svg;
}

/** A button with an icon; `label` is its text, or only its tooltip when `iconOnly`. */
export function iconButton(name, label, onClick, { iconOnly = false, className = '' } = {}) {
  const button = element('button', { className: `${iconOnly ? 'icon-button ' : ''}${className}`.trim(), type: 'button' }, icon(name));
  if (iconOnly) {
    button.title = label;
    button.ariaLabel = label;
  } else {
    button.append(element('span', { textContent: label }));
  }
  button.addEventListener('click', onClick);
  return button;
}
