# Action buttons: a rectangle with a sign in a square three quarters of the
# shorter side wide, in its middle. `u` is the sign's size, from (a, t).

shape actionButtonForwardNext
u = ss*3/4
a = cx - u/2
t = cy - u/2
seg sign
  M a+u,cy L a,t a,t+u Z
path noline
  R 0,0,w,h @sign
path noline fill:darken
  @sign
path fill:none
  @sign
path fill:none
  R 0,0,w,h

shape actionButtonBackPrevious
u = ss*3/4
a = cx - u/2
t = cy - u/2
seg sign
  M a,cy L a+u,t a+u,t+u Z
path noline
  R 0,0,w,h @sign
path noline fill:darken
  @sign
path fill:none
  @sign
path fill:none
  R 0,0,w,h

shape actionButtonEnd
u = ss*3/4
a = cx - u/2
t = cy - u/2
seg sign
  M a+u*3/4,cy L a,t a,t+u Z R a+u*7/8,t,a+u,t+u
path noline
  R 0,0,w,h @sign
path noline fill:darken
  @sign
path fill:none
  @sign
path fill:none
  R 0,0,w,h

shape actionButtonBeginning
u = ss*3/4
a = cx - u/2
t = cy - u/2
seg sign
  M a+u/4,cy L a+u,t a+u,t+u Z R a,t,a+u/8,t+u
path noline
  R 0,0,w,h @sign
path noline fill:darken
  @sign
path fill:none
  @sign
path fill:none
  R 0,0,w,h

shape actionButtonReturn
u = ss*3/4
a = cx - u/2
t = cy - u/2
seg sign
  M a+u,t+u/4 L a+u*3/4,t cx,t+u/4 a+u*5/8,t+u/4 a+u*5/8,t+u*5/8 A u/8,u/8,0,90
  L a+u*3/8,t+u*3/4 A u/8,u/8,90,90 L a+u/4,t+u/4 a,t+u/4 a,t+u*5/8 A u*3/8,u*3/8,180,-90
  L cx,t+u A u*3/8,u*3/8,90,-90 L a+u*7/8,t+u/4 Z
path noline
  R 0,0,w,h @sign
path noline fill:darken
  @sign
path fill:none
  @sign
path fill:none
  R 0,0,w,h

shape actionButtonHelp
u = ss*3/4
a = cx - u/2
t = cy - u/2
seg sign
  M a+u*3/14,t+u*2/7 A u*2/7,u*2/7,180,180 A u/7,u*3/14,0,90 A u/14,u*3/28,270,-90
  L a+u*4/7,t+u*3/4 a+u*3/7,t+u*3/4 a+u*3/7,t+u*17/28 A u/7,u*3/14,180,90
  A u/14,u*3/28,90,-90 A u/7,u/7,0,-180 Z
  E cx,t+u*25/28,u*3/28,u*3/28
path noline
  R 0,0,w,h @sign
path noline fill:darken
  @sign
path fill:none
  @sign
path fill:none
  R 0,0,w,h

shape actionButtonSound
u = ss*3/4
a = cx - u/2
t = cy - u/2
seg sign
  M a,t+u*5/16 L a,t+u*11/16 a+u*5/16,t+u*11/16 a+u*5/8,t+u a+u*5/8,t a+u*5/16,t+u*5/16 Z
path noline
  R 0,0,w,h @sign
path noline fill:darken
  @sign
path fill:none
  @sign M a+u*3/4,t+u*5/16 L a+u,t+u/8 M a+u*3/4,cy L a+u,cy M a+u*3/4,t+u*11/16 L a+u,t+u*7/8
path fill:none
  R 0,0,w,h

shape actionButtonMovie
u = ss*3/4
a = cx - u/2
t = cy - u/2
seg sign
  M a,t+u*5280/21600 L a,t+u*9555/21600 a+u*1455/21600,t+u*9555/21600
  a+u*1905/21600,t+u*9067/21600 a+u*2325/21600,t+u*9067/21600 a+u*2325/21600,t+u*15592/21600
  a+u*17010/21600,t+u*15592/21600 a+u*17010/21600,t+u*13342/21600
  a+u*19335/21600,t+u*13342/21600 a+u*20595/21600,t+u*14580/21600 a+u,t+u*14580/21600
  a+u,t+u*6630/21600 a+u*20595/21600,t+u*6630/21600 a+u*19725/21600,t+u*7492/21600
  a+u*17010/21600,t+u*7492/21600 a+u*17010/21600,t+u*6630/21600
  a+u*16155/21600,t+u*5730/21600 a+u*1905/21600,t+u*5730/21600 a+u*1455/21600,t+u*5280/21600 Z
path noline
  R 0,0,w,h @sign
path noline fill:darken
  @sign
path fill:none
  @sign
path fill:none
  R 0,0,w,h

shape actionButtonDocument
u = ss*3/4
a = cx - u/2
t = cy - u/2
x1 = cx - ss*9/32
x2 = cx + ss*9/32
f = ss*3/16
seg sign
  M x1,t L x2-f,t x2,t+f x2,t+u x1,t+u Z
path noline
  R 0,0,w,h @sign
path noline fill:darkenLess
  @sign
path noline fill:darken
  M x2-f,t L x2-f,t+f x2,t+f Z
path fill:none
  @sign M x2,t+f L x2-f,t+f x2-f,t
path fill:none
  R 0,0,w,h

shape actionButtonInformation
u = ss*3/4
a = cx - u/2
t = cy - u/2
seg letter
  E cx,t+u/8,u*3/32,u*3/32
  M a+u*5/16,t+u*5/16 L a+u*19/32,t+u*5/16 a+u*19/32,t+u*13/16 a+u*11/16,t+u*13/16
  a+u*11/16,t+u*7/8 a+u*5/16,t+u*7/8 a+u*5/16,t+u*13/16 a+u*13/32,t+u*13/16
  a+u*13/32,t+u*3/8 a+u*5/16,t+u*3/8 Z
path noline
  R 0,0,w,h E cx,cy,u/2,u/2
path noline fill:darken
  E cx,cy,u/2,u/2 @letter
path noline fill:lighten
  @letter
path fill:none
  E cx,cy,u/2,u/2 @letter
path fill:none
  R 0,0,w,h

shape actionButtonHome
u = ss*3/4
a = cx - u/2
t = cy - u/2
seg house
  M cx,t L a,cy a+u/8,cy a+u/8,t+u a+u*7/8,t+u a+u*7/8,cy a+u,cy a+u*13/16,t+u*5/16
  a+u*13/16,t+u/16 a+u*11/16,t+u/16 a+u*11/16,t+u*3/16 Z
path noline
  R 0,0,w,h @house
path noline fill:darkenLess
  M a+u*13/16,t+u*5/16 L a+u*13/16,t+u/16 a+u*11/16,t+u/16 a+u*11/16,t+u*3/16 Z
  M a+u/8,cy L a+u/8,t+u a+u*7/16,t+u a+u*7/16,t+u*3/4 a+u*9/16,t+u*3/4 a+u*9/16,t+u
  a+u*7/8,t+u a+u*7/8,cy Z
path noline fill:darken
  M cx,t L a,cy a+u,cy Z R a+u*7/16,t+u*3/4,a+u*9/16,t+u
path fill:none
  @house M a+u*11/16,t+u*3/16 L a+u*13/16,t+u*5/16 M a+u*7/8,cy L a+u/8,cy
  M a+u*7/16,t+u L a+u*7/16,t+u*3/4 a+u*9/16,t+u*3/4 a+u*9/16,t+u
path fill:none
  R 0,0,w,h
