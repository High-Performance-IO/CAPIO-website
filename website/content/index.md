---
title: Home
hide:
  - navigation
  - toc
---

<div class="capio-hero" markdown>

![CAPIO](assets/images/icons/capio.svg){ .capio-hero-logo }

<div markdown>

# Cross-Application Programmable I/O { .capio-hero-title }

Inject streaming capabilities into file-based legacy workflows.
{ .capio-hero-subtitle }

[Get started](https://capio.hpc4ai.it/docs/capio_user.html){ .md-button .md-button--primary }
[Download](https://github.com/High-Performance-IO/capio/releases/latest){ .md-button }

</div>

</div>

CAPIO (Cross-Application Programmable I/O) is a middleware aimed at injecting
streaming capabilities into workflow steps **without changing the application
codebase**. It has been proven to work with C/C++ binaries, Fortran binaries,
Java, Python and Bash. CAPIO also improves workflow execution times by improving
burst-write performance.

[Learn more :material-arrow-right:](https://capio.hpc4ai.it/docs/){ .md-button }

## Components

<div class="capio-components">
<a class="capio-component" href="https://capio.hpc4ai.it/docs/capio_user.html"><span class="capio-icon"><img src="assets/images/icons/capio.svg" alt=""></span><span><strong>CAPIO</strong><small>Middleware that injects streaming into workflows</small></span></a>
<a class="capio-component" href="https://capio.hpc4ai.it/docs/capiocl_user.html"><span class="capio-icon"><img src="assets/images/icons/capio-cl.svg" alt=""></span><span><strong>CAPIO-CL</strong><small>Coordination language of the workflows</small></span></a>
<a class="capio-component" href="https://capio.hpc4ai.it/docs/pycapio_user.html"><span class="capio-icon"><img src="assets/images/icons/pycapio.svg" alt=""></span><span><strong>PyCAPIO</strong><small>CAPIO for Python applications</small></span></a>
<a class="capio-component" href="https://capio.hpc4ai.it/docs/calf_user.html"><span class="capio-icon"><img src="assets/images/icons/calf.svg" alt=""></span><span><strong>CALF</strong><small>Logging library</small></span></a>
<a class="capio-component" href="https://capio.hpc4ai.it/docs/tools_user.html"><span class="capio-icon"><img src="assets/images/icons/capio-tools.svg" alt=""></span><span><strong>capio-tools</strong><small>Monitor and configuration editors</small></span></a>
</div>

## Easy install with SPACK

CAPIO can be installed with [SPACK](https://spack.io) in two steps:

```bash
# 1. Add the HPIO SPACK repository to your local installation of SPACK
spack repo add https://github.com/High-Performance-IO/hpio-spack.git

# 2. Automatically download, build and install CAPIO and all its dependencies
spack install capio
```

## Integrations

CAPIO integrates with several Workflow Management Systems (WFMs):

=== "DagOn"

    CAPIO has been integrated with DagOn. For more information, please visit the
    [DagOn-CAPIO official website](https://dagoncapio.uniparthenope.it).

=== "StreamFlow"

    We are actively working to integrate CAPIO with StreamFlow. Please come back
    soon for more information!

=== "Dispel4py"

    We have successfully integrated CAPIO with the workflow management system
    [Dispel4py](https://github.com/StreamingFlow/d4py). To see an example of how
    to use it, take a look at
    [our GitHub repository](https://github.com/alpha-unito/capio-d4py-xcorr).

## Showcase

CAPIO has been involved in several applications, and more generally in a number
of different European-funded projects.

<div class="grid cards" markdown>

-   __[1000 Genome](https://www.internationalgenome.org/)__

    ---

    The 1000 Genome workflow is involved in sequencing the human genome. CAPIO
    has shown that it is capable of enhancing execution times for the 1000
    Genome workflow.

-   __[ADMIRE](https://admire-eurohpc.eu/)__

    ---

    The ADMIRE (Adaptive Multi-tier Intelligent data manager for Exascale)
    project, funded by the EU, has used CAPIO to improve performance in the
    weather-forecast use case.

-   __[EUPEX](https://eupex.eu/)__

    ---

    The EUPEX project aims at providing a software stack for the exascale
    European initiative. CAPIO has been inserted inside the storage architecture
    tool set.

-   __[ACROSS](https://www.acrossproject.eu/)__

    ---

    The ACROSS project provides a software stack for (but not limited to)
    numerical simulations. CAPIO has been used together with the STAR-CCM
    simulator.

</div>

## A joint project from

<div class="grid cards capio-partners" markdown>

-   [![UniTO](assets/images/logo-sigillo.svg){ .capio-partner-logo }](http://alpha.di.unito.it)

    __UniTO__ — University of Torino, [alpha parallel group](http://alpha.di.unito.it)

-   [![UniPi](assets/images/logo-pisa.svg){ .capio-partner-logo }](https://www.unipi.it/)

    __UniPi__ — [University of Pisa](https://www.unipi.it/)

</div>

## Team

<div class="grid cards capio-team" markdown>

-   ![Marco Edoardo Santimaria](assets/images/santimaria.png){ .capio-avatar }

    __[Marco Edoardo Santimaria](https://alpha.di.unito.it/marco-santimaria/)__

    Designer & maintainer

-   ![Iacopo Colonnelli](assets/images/colonnelli.png){ .capio-avatar }

    __[Iacopo Colonnelli](https://alpha.di.unito.it/iacopo-colonnelli/)__

    Workflow expert & maintainer

-   ![Barbara Cantalupo](assets/images/cantalupo.jpg){ .capio-avatar }

    __[Barbara Cantalupo](https://alpha.di.unito.it/barbara-cantalupo/)__

    Project Manager

-   ![Massimo Torquati](assets/images/massimo-2025-263x300.jpeg){ .capio-avatar }

    __[Massimo Torquati](http://calvados.di.unipi.it/paragroup/torquati/)__

    Designer

-   ![Marco Aldinucci](assets/images/aldinucci.png){ .capio-avatar }

    __[Marco Aldinucci](https://alpha.di.unito.it/marco-aldinucci/)__

    Designer

-   ![Alberto Riccardo Martinelli](assets/images/martinelli-150x150.jpg){ .capio-avatar }

    __[Alberto Riccardo Martinelli](https://alpha.di.unito.it/)__

    Former designer & maintainer

</div>

---

<div class="capio-footer" markdown>
© Copyright 2025 UniTO &amp; UniPi
</div>
