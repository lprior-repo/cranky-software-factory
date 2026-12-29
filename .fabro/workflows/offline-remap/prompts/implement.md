Implement one offline remap for `{{ inputs.bead }}`. First read `.csf/brief/{{ inputs.bead }}.md`, then inspect `git status --short` and the actual diff against the base recorded in `.csf/env`. Continue existing work rather than starting over.

{% include "task.md" %}
