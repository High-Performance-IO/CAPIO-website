# CAPIO-CL editor

The CAPIO-CL tool creates and edits the CAPIO-CL document of a workflow. The document is checked and written by the CAPIO-CL
library, always in version 2.0.

![The CAPIO-CL tool](media/workflow.png)

- **Open** reads a document of any version, in YAML or JSON. Older versions are upgraded.
- **Add file** and **Add group** open a dialog. A row of the lists, or a file of the data flow, opens the same dialog.
- **Producers** and **Consumers** suggest the applications that the document already names. Enter or a comma adds a name.
- **Save** writes `workflow.yaml` where you choose. Until then the document is only a draft, which the program keeps.

The fields correspond to those of [CAPIO-CL 2.0](../manual/capiocl/user/syntax_v2.md). The rules are explained in
[Semantics](../manual/capiocl/user/semantics.md).
