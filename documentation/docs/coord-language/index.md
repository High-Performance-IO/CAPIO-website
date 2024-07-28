# CAPIO-CL: CAPIO Coordination Language

CAPIO-CL is a new I/O coordination language that allows users to annotate file-based workflow data dependencies with synchronization semantics information related to files and directories.
CAPIO-CL, aims to enable the transparent overlap of computation and I/O operations among distinct producer-consumer application modules.

The language used for expressing the I/O coordination language syntax and semantics is JSON (JavaScript Object Notation). JSON is not tied to any particular programming language or platform and is widely supported across various programming languages (Java, C++, Python, etc.).

Although it is not the most commonly adopted language in the context of high-level coordination languages for expressing parallel computations, it provides automatic syntax validation features through the JSON schema. Using JSON can make the learning curve less steep for the users.

## Schema

Since CAPIO-CL uses JSON, a JSON schema is available at `https://capio.hpc4ai.it/schema` to provide automatic syntax validation. 
>> Note that the schema **does not perform semantic validation** on the configuration file itself!