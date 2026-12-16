/*  driver.pl -- host driver: load a user program, render its model/1
    =================================================================

    The host (Rust) runs two queries per render.  First

        render(+Clauses, -Result)

    with the user program already split into clauses (by bpmn-syntax):

        Clauses     = [c(Line, Chars), ...]
        Result      = result(Outcome, Diagnostics)
        Outcome     = rendered(Problems) | no_model | failed(Message)
        Problems    = [problem(Code, [Arg, ...]), ...]   (from bpmn_check/2)
        Diagnostics = [diagnostic(Line, Message), ...]

    where Message and Arg are atoms.  Then, if the outcome was rendered,

        write_diagram

    writes the BPMN 2.0 XML to user_error, and

        analyse(-Analysis)

    runs the bounded token game of bpmn_soundness/3 on the same model:

        Analysis = analysis(Sound, States, Truncated, Findings) | none
                 | failed(Message)
        Findings = [no_proper_end | deadlock([Id, ...]) | cannot_complete
                    | dead_activity(Id) | unbounded(Id)
                    | multiple_tokens(FlowId), ...]

    with Sound and Truncated true or false and none if there is no model.
    A truncated analysis only reports what holds regardless of the states it
    did not explore: deadlocks and tokens that pile up.  Large char lists are not
    returned as answers because Scryer's answer conversion is quadratic in
    their length; the host captures the stream instead.

    Why not consult the program?  The system loader aborts on the first
    failing directive (e.g. `:- use_module(bpmn).`, which has no file to
    load in the browser) and leaves the machine unusable.  Here every clause
    is read and asserted on its own inside catch/3, so one bad clause yields
    a diagnostic and the rest of the program still loads.

    Both predicates are deterministic and never fail or throw.
*/

:- module(driver, [render/2, write_diagram/0, analyse/1]).

:- use_module(library(bpmn)).
:- use_module(library(charsio)).
:- use_module(library(dcgs)).
:- use_module(library(format)).
:- use_module(library(iso_ext)).
:- use_module(library(lists)).

%  owned(Name, Arity): user predicates created by the current program.
:- dynamic(owned/2).

render(Clauses, result(Outcome, Diagnostics)) :-
    bb_put(driver_diagram, []),
    unload,
    load(Clauses, Diagnostics),
    outcome(Outcome),
    catch(flush_output(user_output), _, true),
    catch(flush_output(user_error), _, true).

write_diagram :-
    bb_get(driver_diagram, Xml),
    bb_put(driver_diagram, []),
    catch(( format(user_error, "~s", [Xml]), flush_output(user_error) ), _, true).

%  The analysis must stay well within the host's time limit for a request.
analysis_max_states(2000).

analyse(Analysis) :-
    catch(analyse_(Analysis), E, ( message(E, M), Analysis = failed(M) )).

analyse_(Analysis) :-
    (   owned(model, 1), once(user:model(Model)), nonvar(Model), Model = bpmn(_, _)
    ->  analysis_max_states(Max),
        bpmn_soundness(Model, [max_states-Max], soundness(Props)),
        bpmn_db(Model, Db),
        memberchk(sound-Sound, Props),
        memberchk(states-States, Props),
        memberchk(truncated-Truncated, Props),
        findall(F, ( finding(Db, Props, F), ( Truncated == true -> certain(F) ; true ) ),
                Findings),
        Analysis = analysis(Sound, States, Truncated, Findings)
    ;   Analysis = none
    ).

finding(_, Props, no_proper_end) :-
    memberchk(final_reachable-false, Props).
finding(Db, Props, deadlock(Waiting)) :-
    memberchk(deadlocks-count(_, examples(States)), Props),
    member(State, States),
    findall(Id, ( member(Token, State), token_place(Db, Token, Id) ), Ids),
    sort(Ids, Waiting).
finding(_, Props, cannot_complete) :-
    memberchk(final_reachable-true, Props),
    memberchk(deadlocks-count(0, _), Props),
    memberchk(no_option_to_complete-N, Props), N > 0.
finding(_, Props, dead_activity(Id)) :-
    memberchk(dead_activities-Ids, Props),
    member(Id, Ids).
finding(_, Props, unbounded(Id)) :-
    memberchk(unsafe_tokens-Tokens, Props),
    member(Token, Tokens),
    token_element(Token, Id).
finding(_, Props, multiple_tokens(Flow)) :-
    memberchk(multiple_tokens-Tokens, Props),
    member(f(Flow), Tokens).

certain(deadlock(_)).
certain(unbounded(_)).
certain(multiple_tokens(_)).

%  token_place(+Db, +Token, -Node): where a token waits
token_place(Db, f(F), T) :- memberchk(flow(F, _, T, _, _), Db).
token_place(_, e(N), N).
token_place(_, a(N), N).
token_place(_, avail(N, _), N).

%  token_element(+Token, -Id): the diagram element a token belongs to
token_element(f(F), F).
token_element(m(M), M).
token_element(e(N), N).
token_element(a(N), N).
token_element(avail(N, _), N).
token_element(fired(N), N).

/* ---------------------------------------------------------------------
   Loading
   --------------------------------------------------------------------- */

unload :-
    (   retract(owned(Name, Arity)),
        catch(abolish(user:Name/Arity), _, true),
        false
    ;   true
    ).

load([], []).
load([c(Line, Chars)|Cs], Ds0) :-
    catch(( read_term_from_chars(Chars, Term, []),
            expand(Term, Terms),
            load_terms(Terms, Line, Ds0, Ds) ),
          E,
          ( message(E, M), Ds0 = [diagnostic(Line, M)|Ds] )),
    load(Cs, Ds).

%  term_expansion/2 hooks in user (library(dcgs) installs one for -->).
expand(Term0, Terms) :-
    (   catch(user:term_expansion(Term0, Term), _, false)
    ->  (   Term = throw_dcg_expansion_error(E) -> throw(E)
        ;   Term = [_|_] -> Terms = Term
        ;   Term == [] -> Terms = []
        ;   Terms = [Term]
        )
    ;   Terms = [Term0]
    ).

load_terms([], _, Ds, Ds).
load_terms([T|Ts], Line, Ds0, Ds) :-
    load_term(T, Line, Ds0, Ds1),
    load_terms(Ts, Line, Ds1, Ds).

load_term(Term, _, _, _) :-
    var(Term), !,
    throw(error(instantiation_error, load/1)).
load_term((:- Directive), Line, Ds0, Ds) :- !,
    directive(Directive, Line, Ds0, Ds).
load_term(Clause, _, Ds, Ds) :-
    clause_head(Clause, Head),
    functor(Head, Name, Arity),
    assertz(user:Clause),
    (   owned(Name, Arity) -> true
    ;   assertz(owned(Name, Arity))
    ).

clause_head((Head :- _), Head) :- !.
clause_head(Head, Head).

%  Modules: bpmn and the system libraries are compiled in; there are no
%  files to load in the browser.
directive(use_module(M), Line, Ds0, Ds) :- !,
    directive(use_module(M, all), Line, Ds0, Ds).
directive(use_module(M0, Imports), Line, Ds0, Ds) :- !,
    (   library_module(M0, M)
    ->  (   Imports == all -> user:use_module(M) ; user:use_module(M, Imports) ),
        Ds0 = Ds
    ;   unsupported(Line, "only bpmn and library(_) modules are available: ~q", [M0], Ds0, Ds)
    ).
directive(initialization(G), Line, Ds0, Ds) :- !,
    unsupported(Line, "initialization/1 goals are not run here: ~q", [G], Ds0, Ds).
directive(initialization(G, _), Line, Ds0, Ds) :- !,
    directive(initialization(G), Line, Ds0, Ds).
directive(Goal, Line, Ds0, Ds) :-
    (   call(user:Goal) -> Ds0 = Ds
    ;   unsupported(Line, "directive failed: ~q", [Goal], Ds0, Ds)
    ).

library_module(bpmn, library(bpmn)).
library_module(library(L), library(L)).

unsupported(Line, Format, Args, [diagnostic(Line, M)|Ds], Ds) :-
    formatted(Format, Args, M).

/* ---------------------------------------------------------------------
   Rendering
   --------------------------------------------------------------------- */

outcome(Outcome) :-
    catch(outcome_(Outcome), E, ( message(E, M), Outcome = failed(M) )).

outcome_(Outcome) :-
    (   \+ owned(model, 1)
    ->  Outcome = no_model
    ;   once(user:model(Model))
    ->  model_outcome(Model, Outcome)
    ;   Outcome = failed('model/1 has no solution')
    ).

model_outcome(Model, Outcome) :-
    (   nonvar(Model), Model = bpmn(_, _)
    ->  bpmn_check(Model, Ps),
        maplist(problem, Ps, Problems),
        bpmn_chars(Model, Xml),
        bb_put(driver_diagram, Xml),
        Outcome = rendered(Problems)
    ;   formatted("model/1 must yield bpmn(Id, Items), not ~q", [Model], M),
        Outcome = failed(M)
    ).

problem(P, problem(Code, Args)) :-
    P =.. [Code|As],
    maplist(arg_atom, As, Args).

arg_atom(A, Atom) :-
    (   atom(A) -> Atom = A
    ;   formatted("~q", [A], Atom)
    ).

message(error(syntax_error(What), _), M) :- !,
    formatted("syntax error: ~w", [What], M).
message(error(Formal, _), M) :- !,
    formatted("~q", [Formal], M).
message(Ball, M) :-
    formatted("uncaught exception: ~q", [Ball], M).

formatted(Format, Args, Atom) :-
    phrase(format_(Format, Args), Cs),
    atom_chars(Atom, Cs).
