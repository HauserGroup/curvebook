# Opinionated, and we show our work

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> These are unstable working discussion notes under active iteration. **Agents and contributors MUST NOT treat this file as policy, cite it as a binding rule, or implement changes from it.**

CurveBook is desktop software for scientific tables, statistics, curve fitting and publication figures. This note sums up a discussion about what its design philosophy should be. It started with a practical worry, menus that keep growing, and ended with a proposed philosophy and a way to structure it. I'd like a gut check.

> **Opinionated, and we show our work.** CurveBook takes positions on statistics, figure design and interface instead of offering every option equally. Every position states its reason and cites published evidence wherever it exists. Defaults stay visible, and you can usually depart from them.

## The proposed structure

```
 Problem ─► Plan ─► Data ─► Analysis ─► Conclusion ─► Share and reproduce
 └──────────────── stages of the scientist's work ─────────────────────┘
   decide what matters at each point, and so what each surface must SAY

 + Working with the tool itself (finding commands, learning, coming back)

 Principles that apply everywhere ── decide how things LOOK and BEHAVE
            │
 Spec rules, each stating its reason ── sizes, placement, wording
```

## It started with menus that keep growing

Scientific software can't stay small: a reviewer asks for one specific correction, and the option has to exist. What the interface-design literature says about that:

- **Wide and shallow beats deep.** Every extra submenu level is another chance to take a wrong turn.
- **Bloat is interference, not number.** People don't mind how many features exist, only unfamiliar ones getting in the way of the ones they use (McGrenere & Moore, 2000).
- **Stable beats adaptive.** Menus that rearrange themselves by use destroy the spatial memory experts rely on (Findlater & McGrenere, 2004).
- **Put commands where they act**, on the object they apply to, and give everything else a search box.
- **Teach the fast path.** Every menu use should show the shortcut, so novices become experts (Cockburn et al., 2007).

The aim this points to is not fewer features but **a known place for everything**: the tools for the current job within reach, everything else in labelled drawers that never move.

## We had aims, not a philosophy

Each of CurveBook's design specs opens with a one-line aim: get from data to a correct, publishable result without friction; keep the interface quiet so the data carries the weight; make figures ready to submit; write a manual people can trust. But nothing tied those together or said what to do when they conflict. Statistics already had its own detailed philosophy; design didn't.

## The philosophy, and two caveats

The statement above applies across statistics, figures and interface. It's already how the statistics side works: recommended defaults, stated reasons, familiar alternatives one choice away. Two things it has to handle honestly:

- **"Usually", not "always".** Some positions are refusals rather than defaults. For example, *P* values are always shown as numbers, never only as stars. The few refusals should be listed, each with its reason.
- **Evidence is often thin for interface and figures.** Many positions there rest on convention or familiarity. They should say so plainly rather than reach for a citation. Being honest about weak evidence is also showing your work.

## Which questions deserve a position

A default is already a position, whether or not anyone meant it, because most people never change defaults. So the question is which decisions are worth making on purpose and writing down. Two questions sort them: how much does it change what the scientist concludes, and how good are the grounds for choosing?

| | **Strong grounds** | **Weak grounds** |
|---|---|---|
| **High consequence** | **Take a position.** What the philosophy is for. | **Don't choose for them.** Show options side by side, labelled with what each assumes. |
| **Low consequence** | **Make it a rule** in the spec. No philosophy needed. | **Follow convention** and move on. |

One more test: *could a reasonable, informed person choose the other way?* If not, it isn't a position, it's just correctness ("never lose data"). If they could, and CurveBook chooses anyway, it owes its reason.

## Design frameworks didn't fit; the scientist's work does

We looked for an existing "ontology of design" to decide which areas to cover. Garrett's five planes (strategy, scope, structure, skeleton, surface) were built for websites. Munzner's nested model covers only visualisation. Design-rationale schemes such as IBIS and QOC say how to write a decision down, not which areas exist. ISO 9241-110 and Cognitive Dimensions are criteria for judging, not a map. All of them are about designing products in general, not about doing science.

The better backbone is the scientist's own work. Statistics education has a published version, the PPDAC cycle (Wild & Pfannkuch, 1999). Adapted, with one stage added:

| Stage | What the scientist is doing | Example positions |
|---|---|---|
| Problem | Deciding what the experiment answers | Mostly the scientist's job, not ours |
| Plan | Designing the experiment | Table type, naming the experimental unit |
| Data | Entering, importing, cleaning | Nothing changes the data silently; how exclusions work |
| Analysis | Describing, modelling, graphing | Test defaults, estimates before *P* values, graph defaults |
| Conclusion | Interpreting and reporting | Methods report wording, figures for the paper |
| Share and reproduce | Sending, archiving, reopening months later | File formats, provenance, exports |

Within each stage, a position can be about the method, how it's shown, how it's operated or how it's worded. One area isn't a stage: working with the tool itself. That's where the menu question lives. Reading then attaches to stages, and a stage with nothing behind it shows a gap.

## Getting back down to "how should a header look"

The stages don't reach a header directly. That's why the philosophy needs two parts:

- **What a header says comes from the stage.** On a results sheet it shows your work: which analysis ran, on which data, and whether it's up to date.
- **How it looks comes from principles that apply everywhere.** Chrome stays quiet so the work carries the weight; the same thing looks the same everywhere; things sit where people expect them.

The specs already hold the detailed rules, so the chain exists:

> 32 pt header height → "all panel headers share one height" → "one hand everywhere" → *Opinionated, and we show our work*

What's missing is the link from rule to principle: the rule says *what* but not *why*. Under this philosophy each rule states its reason in a line, and says plainly when the reason is convention. That keeps the philosophy itself short: it needs the stages, a handful of principles that apply everywhere, and the requirement that every rule traces up and explains itself.

## Questions for you

1. Does "Opinionated, and we show our work" hold up? Too strong, too weak, or missing something?
2. Are the scientist's work stages the right backbone, or is there a framework we've missed?
3. Is the two-part split sound: stages decide what a surface says, principles that apply everywhere decide how it looks?
4. Is the sorting of which questions deserve a position useful, or would you sort them differently?

## References

- Cockburn, A., Gutwin, C. & Greenberg, S. (2007). A predictive model of menu performance. *CHI 2007*.
- Findlater, L. & McGrenere, J. (2004). A comparison of static, adaptive, and adaptable menus. *CHI 2004*.
- Garrett, J. J. (2002). *The Elements of User Experience*.
- Green, T. R. G. & Petre, M. (1996). Usability analysis of visual programming environments: a "cognitive dimensions" framework. *Journal of Visual Languages and Computing*.
- Kunz, W. & Rittel, H. (1970). Issues as elements of information systems.
- MacLean, A., Young, R., Bellotti, V. & Moran, T. (1991). Questions, options, and criteria: elements of design space analysis. *Human–Computer Interaction*.
- McGrenere, J. & Moore, G. (2000). Are we all in the same "bloat"? *Graphics Interface 2000*.
- Munzner, T. (2009). A nested model for visualization design and validation. *IEEE TVCG*.
- Wild, C. J. & Pfannkuch, M. (1999). Statistical thinking in empirical enquiry. *International Statistical Review*.
