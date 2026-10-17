{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE DataKinds #-}

-- Shared selection kernel in GHC's Linear Haskell, plus a linear refusal/retry.
-- `Slot` is consumed by a `%1` arrow; the payload `Msg` is reusable data, so its
-- fields are marked `%'Many`. There is no borrow type: a view is a copy of Msg.

module Main where

import GHC.Exts (Multiplicity(..))

data Msg = Msg { kind %'Many :: Int, value %'Many :: Int }

data Slot = Slot { unSlot %'Many :: Msg }

data Tally = Tally !Int !Int !Int !Int
  deriving Show

zero :: Tally
zero = Tally 0 0 0 0

account :: Tally -> Tally
account (Tally count total kinds calls) =
  Tally count total kinds (calls + 1)

addFields :: Tally -> Msg -> Tally
addFields (Tally count total kinds calls) (Msg msgKind value) =
  Tally (count + 1) (total + value) (kinds + msgKind) calls

-- The list is linear in its elements: matching Slot consumes that slot once.
each :: Int -> [Slot] %1 -> Tally -> Tally
each _ [] tally = tally
each minimum (Slot (Msg msgKind value) : rest) tally
  | msgKind == 1 && value >= minimum =
      each minimum rest (addFields (account (account tally)) (Msg msgKind value))
  | otherwise = each minimum rest tally

mkSlots :: () -> [Slot]
mkSlots () =
  [ Slot (Msg 0 3)
  , Slot (Msg 1 10)
  , Slot (Msg 1 20)
  ]

offer :: Int -> Slot %1 -> Either Slot Slot
offer 0 slot = Left slot
offer _ slot = Right slot

takeSlot :: Slot %1 -> Int
takeSlot (Slot (Msg _ value)) = value + 100

retry :: Either Slot Slot %1 -> Int
retry (Left slot) = retry (offer 1 slot)
retry (Right slot) = takeSlot slot

main :: IO ()
main = do
  print (each 10 (mkSlots ()) zero)
  print (each 20 (mkSlots ()) zero)
  print (retry (offer 0 (Slot (Msg 0 7))))
