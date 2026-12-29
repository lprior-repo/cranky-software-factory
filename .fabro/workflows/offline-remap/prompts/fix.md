Resume `{{ inputs.bead }}` in place. Read `.csf/brief/{{ inputs.bead }}.md`, the current diff against the base in `.csf/env`, the previous failure or verdicts and the relevant log tail in `.csf/logs/{{ inputs.bead }}/` or `.csf/logs/titania/`. If interrupted, continue from the existing edits. Repair every demonstrated defect in the smallest diff, including regression coverage. Do not retry a failed command on identical inputs. Never approve or suppress Titania findings or remove tests. Return directly to the workflow for rechecking.

{% include "task.md" %}
