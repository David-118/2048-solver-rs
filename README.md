# 2048 Solver

This project is mostly a personal project to help learn rust multi-threading. I uploaded it here because I find it was an intersting project.
I have not benchmarked it to compare to my previous attempt in java [https://github.com/David-118/2048-Solver](2048 Solver). 


This rewire was largy inspired by coming across the work of [https://github.com/nneonneo/2048-ai](Robert Xiao) towards the end of my project.
The frankly genius bitwise logic is more or less tranlsated into rust after coming to a sufficent understanding of how it works.

Much of the game logic and heusrtic was derived from his work

The algorithm used is a basic expectimax algorithm, working off of probabilty rather than a maxium depth. The probabilty threshold was also inspired
by the same project, but i went with a simple expectimax algorithm, as I already understood it quite well and this project was more about multi-threading
than the algorithm.


If you want to see a 2048 game reach an insainly high score the orgianl is better, this project is only better if you want to stress test your CPU.


# Preforamnce
This project is able to reach 4096 some what frequenly and sometimes 8192 on the deafult setup.

I have not fully benchmarked this version, frankly it makes my CPU reach concernig temprtures, I am also using signficaly better hardware than when I made the java version.
From watching a few games it seems to achvie simlar scores to my java version, but can explore the trees to a much greater length.
